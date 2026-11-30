//! Minimal dynamic libheif adapter. The library is located explicitly at setup
//! or loaded through the operating system's trusted library search paths.

use anyhow::{Context, Result, bail, ensure};
use image::{DynamicImage, RgbaImage};
use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::OnceLock,
};

type Raw = *mut c_void;
type Release = unsafe extern "C" fn(Raw);
const RGB: c_int = 1;
const RGBA_INTERLEAVED: c_int = 11;
const INTERLEAVED: c_int = 10;
const HEVC: c_int = 1;

#[repr(C)]
struct HeifError {
    code: c_int,
    subcode: c_int,
    message: *const c_char,
}

impl HeifError {
    fn check(self) -> Result<()> {
        if self.code == 0 {
            return Ok(());
        }
        let message = if self.message.is_null() {
            "No further detail".into()
        } else {
            // A libheif call returns a NUL-terminated diagnostic or null.
            unsafe { CStr::from_ptr(self.message) }.to_string_lossy()
        };
        bail!("HEIF error {}.{}: {message}", self.code, self.subcode);
    }
}

#[repr(C)]
struct HeifWriter {
    version: c_int,
    write: unsafe extern "C" fn(Raw, *const c_void, usize, Raw) -> HeifError,
}

macro_rules! functions {
    ($( $name:ident: $kind:ty ),* $(,)?) => {
        #[allow(non_snake_case)] // Symbol names match the C API.
        struct Heif {
            $( $name: $kind, )*
            _library: Library,
        }
        impl Heif {
            fn load(library: Library) -> Result<Self> {
                Ok(Self {
                    // The symbol types mirror libheif's public C headers and the
                    // Library stays alive in this struct for every call.
                    $( $name: unsafe { *library.get(stringify!($name).as_bytes())? }, )*
                    _library: library,
                })
            }
        }
    }
}

functions!(
    heif_context_alloc: unsafe extern "C" fn() -> Raw,
    heif_context_free: Release,
    heif_context_read_from_memory_without_copy: unsafe extern "C" fn(Raw, *const u8, usize, Raw) -> HeifError,
    heif_context_get_number_of_top_level_images: unsafe extern "C" fn(Raw) -> c_int,
    heif_context_get_list_of_top_level_image_IDs: unsafe extern "C" fn(Raw, *mut u32, c_int) -> c_int,
    heif_context_get_image_handle: unsafe extern "C" fn(Raw, u32, *mut Raw) -> HeifError,
    heif_context_get_primary_image_handle: unsafe extern "C" fn(Raw, *mut Raw) -> HeifError,
    heif_image_handle_get_width: unsafe extern "C" fn(Raw) -> c_int,
    heif_image_handle_get_height: unsafe extern "C" fn(Raw) -> c_int,
    heif_image_handle_get_raw_color_profile_size: unsafe extern "C" fn(Raw) -> usize,
    heif_image_handle_get_raw_color_profile: unsafe extern "C" fn(Raw, *mut u8) -> HeifError,
    heif_image_handle_release: Release,
    heif_decode_image: unsafe extern "C" fn(Raw, *mut Raw, c_int, c_int, Raw) -> HeifError,
    heif_image_get_width: unsafe extern "C" fn(Raw, c_int) -> c_int,
    heif_image_get_height: unsafe extern "C" fn(Raw, c_int) -> c_int,
    heif_image_get_plane_readonly: unsafe extern "C" fn(Raw, c_int, *mut c_int) -> *const u8,
    heif_image_get_plane: unsafe extern "C" fn(Raw, c_int, *mut c_int) -> *mut u8,
    heif_image_release: Release,
    heif_have_decoder_for_format: unsafe extern "C" fn(c_int) -> c_int,
    heif_have_encoder_for_format: unsafe extern "C" fn(c_int) -> c_int,
    heif_context_get_encoder_for_format: unsafe extern "C" fn(Raw, c_int, *mut Raw) -> HeifError,
    heif_encoder_set_lossy_quality: unsafe extern "C" fn(Raw, c_int) -> HeifError,
    heif_encoder_release: Release,
    heif_image_create: unsafe extern "C" fn(c_int, c_int, c_int, c_int, *mut Raw) -> HeifError,
    heif_image_add_plane: unsafe extern "C" fn(Raw, c_int, c_int, c_int, c_int) -> HeifError,
    heif_image_set_raw_color_profile: unsafe extern "C" fn(Raw, *const c_char, *const u8, usize) -> HeifError,
    heif_context_encode_image: unsafe extern "C" fn(Raw, Raw, Raw, Raw, *mut Raw) -> HeifError,
    heif_context_write: unsafe extern "C" fn(Raw, *const HeifWriter, Raw) -> HeifError,
);

struct Owned {
    pointer: NonNull<c_void>,
    release: Release,
}

impl Owned {
    fn new(pointer: Raw, release: Release) -> Result<Self> {
        Ok(Self {
            pointer: NonNull::new(pointer).context("libheif returned no object")?,
            release,
        })
    }

    fn as_ptr(&self) -> Raw {
        self.pointer.as_ptr()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // The object was created by libheif and owns its release exactly once.
        unsafe { (self.release)(self.as_ptr()) };
    }
}

static HEIF: OnceLock<std::result::Result<Heif, String>> = OnceLock::new();

fn open() -> Result<Heif> {
    #[cfg(windows)]
    let filename = "libheif.dll";
    #[cfg(target_os = "macos")]
    let filename = "libheif.1.dylib";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let filename = "libheif.so.1";

    let specified = std::env::var_os("FILE_CONVERT_HEIF").map(PathBuf::from);
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|parent| parent.join("engines").join("heif").join(filename))
        })
        .filter(|path| path.is_file());
    let file = specified
        .or(bundled)
        .unwrap_or_else(|| PathBuf::from(filename));
    #[cfg(windows)]
    // Resolve dependent DLLs from the selected library directory and trusted
    // Windows search paths, excluding the current working directory.
    let library = unsafe {
        let flags = if file.is_absolute() {
            0x0000_0100 | 0x0000_1000
        } else {
            0x0000_1000
        };
        libloading::os::windows::Library::load_with_flags(file, flags)?
    }
    .into();
    #[cfg(not(windows))]
    let library = unsafe { Library::new(file)? };
    Heif::load(library)
}

fn library() -> Result<&'static Heif> {
    HEIF.get_or_init(|| open().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(|error| anyhow::anyhow!("Load libheif: {error}"))
}

pub fn available(input: bool, output: bool) -> bool {
    library().is_ok_and(|lib| unsafe {
        (!input || (lib.heif_have_decoder_for_format)(HEVC) != 0)
            && (!output || (lib.heif_have_encoder_for_format)(HEVC) != 0)
    })
}

pub fn decode(
    path: &Path,
    page: u32,
    preserve_profile: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>)> {
    let lib = library()?;
    let file = fs::read(path)?;
    // The context and image handles are dropped before the file buffer.
    unsafe {
        let context = Owned::new((lib.heif_context_alloc)(), lib.heif_context_free)?;
        (lib.heif_context_read_from_memory_without_copy)(
            context.as_ptr(),
            file.as_ptr(),
            file.len(),
            ptr::null_mut(),
        )
        .check()?;
        let mut handle = ptr::null_mut();
        if page == 1 {
            (lib.heif_context_get_primary_image_handle)(context.as_ptr(), &mut handle).check()?;
        } else {
            let folders = (lib.heif_context_get_number_of_top_level_images)(context.as_ptr());
            let count = u32::try_from(folders)?;
            ensure!(
                page <= count && count <= 100_000,
                "HEIF frame {page} is unavailable."
            );
            let mut ids = vec![0; count as usize];
            let count = (lib.heif_context_get_list_of_top_level_image_IDs)(
                context.as_ptr(),
                ids.as_mut_ptr(),
                folders,
            );
            ensure!(
                page <= u32::try_from(count)?,
                "HEIF frame {page} is unavailable."
            );
            (lib.heif_context_get_image_handle)(
                context.as_ptr(),
                ids[(page - 1) as usize],
                &mut handle,
            )
            .check()?;
        }
        let handle = Owned::new(handle, lib.heif_image_handle_release)?;
        let dimensions = (
            (lib.heif_image_handle_get_width)(handle.as_ptr()),
            (lib.heif_image_handle_get_height)(handle.as_ptr()),
        );
        super::image_file::check_dimensions(dimensions.0.try_into()?, dimensions.1.try_into()?)?;
        let mut decoded = ptr::null_mut();
        (lib.heif_decode_image)(
            handle.as_ptr(),
            &mut decoded,
            RGB,
            RGBA_INTERLEAVED,
            ptr::null_mut(),
        )
        .check()?;
        let decoded = Owned::new(decoded, lib.heif_image_release)?;
        let width = u32::try_from((lib.heif_image_get_width)(decoded.as_ptr(), INTERLEAVED))?;
        let height = u32::try_from((lib.heif_image_get_height)(decoded.as_ptr(), INTERLEAVED))?;
        super::image_file::check_dimensions(width, height)?;
        let mut stride = 0;
        let plane = (lib.heif_image_get_plane_readonly)(decoded.as_ptr(), INTERLEAVED, &mut stride);
        let stride = usize::try_from(stride)?;
        let row_size = width as usize * 4;
        ensure!(
            !plane.is_null() && stride >= row_size,
            "libheif returned an invalid pixel plane."
        );
        let mut pixels = Vec::with_capacity(row_size * height as usize);
        for y in 0..height as usize {
            pixels.extend_from_slice(std::slice::from_raw_parts(plane.add(y * stride), row_size));
        }
        let color_profile_size = if preserve_profile {
            (lib.heif_image_handle_get_raw_color_profile_size)(handle.as_ptr())
        } else {
            0
        };
        ensure!(
            color_profile_size <= 16 * 1024 * 1024,
            "The HEIF color profile is too large."
        );
        let profile = if color_profile_size > 0 {
            let mut data = vec![0; color_profile_size];
            (lib.heif_image_handle_get_raw_color_profile)(handle.as_ptr(), data.as_mut_ptr())
                .check()?;
            Some(data)
        } else {
            None
        };
        Ok((
            DynamicImage::ImageRgba8(
                RgbaImage::from_raw(width, height, pixels).context("Invalid HEIF pixel output")?,
            ),
            profile,
        ))
    }
}

type Output = Option<std::io::Error>;

unsafe extern "C" fn write_chunk(
    _context: Raw,
    data: *const c_void,
    size: usize,
    userdata: Raw,
) -> HeifError {
    // libheif calls this synchronously with the pair supplied to context_write.
    let (file, error) = unsafe { &mut *userdata.cast::<(BufWriter<File>, Output)>() };
    let bytes = if size == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) }
    };
    match file.write_all(bytes) {
        Ok(()) => HeifError {
            code: 0,
            subcode: 0,
            message: c"OK".as_ptr(),
        },
        Err(failure) => {
            *error = Some(failure);
            HeifError {
                code: 9,
                subcode: 0,
                message: c"Could not write HEIF bytes".as_ptr(),
            }
        }
    }
}

pub fn encode(
    path: &Path,
    image: &DynamicImage,
    quality: u32,
    profile: Option<&[u8]>,
) -> Result<()> {
    let lib = library()?;
    let pixels = image.to_rgba8();
    let width = i32::try_from(pixels.width())?;
    let height = i32::try_from(pixels.height())?;
    let mut output = (BufWriter::new(File::create(path)?), None::<std::io::Error>);
    unsafe {
        let context = Owned::new((lib.heif_context_alloc)(), lib.heif_context_free)?;
        let mut encoder = ptr::null_mut();
        (lib.heif_context_get_encoder_for_format)(context.as_ptr(), HEVC, &mut encoder).check()?;
        let encoder = Owned::new(encoder, lib.heif_encoder_release)?;
        (lib.heif_encoder_set_lossy_quality)(encoder.as_ptr(), quality.try_into()?).check()?;

        let mut frame = ptr::null_mut();
        (lib.heif_image_create)(width, height, RGB, RGBA_INTERLEAVED, &mut frame).check()?;
        let frame = Owned::new(frame, lib.heif_image_release)?;
        (lib.heif_image_add_plane)(frame.as_ptr(), INTERLEAVED, width, height, 8).check()?;
        let mut stride = 0;
        let plane = (lib.heif_image_get_plane)(frame.as_ptr(), INTERLEAVED, &mut stride);
        let stride = usize::try_from(stride)?;
        let row_size = width as usize * 4;
        ensure!(
            !plane.is_null() && stride >= row_size,
            "libheif returned an invalid pixel plane."
        );
        for (y, row) in pixels.as_raw().chunks_exact(row_size).enumerate() {
            ptr::copy_nonoverlapping(row.as_ptr(), plane.add(y * stride), row_size);
        }
        if let Some(profile) = profile {
            (lib.heif_image_set_raw_color_profile)(
                frame.as_ptr(),
                c"prof".as_ptr(),
                profile.as_ptr(),
                profile.len(),
            )
            .check()?;
        }
        (lib.heif_context_encode_image)(
            context.as_ptr(),
            frame.as_ptr(),
            encoder.as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
        .check()?;
        let writer = HeifWriter {
            version: 1,
            write: write_chunk,
        };
        let result =
            (lib.heif_context_write)(context.as_ptr(), &writer, ptr::from_mut(&mut output).cast());
        if let Some(failure) = output.1.take() {
            return Err(failure.into());
        }
        result.check()?;
    }
    output.0.flush()?;
    Ok(())
}
