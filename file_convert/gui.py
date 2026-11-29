"""Native Windows interface for the shared planner and worker."""

from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from functools import lru_cache
from io import BytesIO
import ctypes
import os
from pathlib import Path
import queue
import threading
from time import monotonic
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

from .core import Input, Options, Request, copies_original, execute, plan, scan_inputs
from .desktop import (ACCENT, BLOCKED_SELECTION, CHROME, CHROME_TEXT, FONT, INK, LIMITATION, MONO,
                      MUTED, PAPER, RECESS, ROW_ALT, RULE, SELECTION, ViewMarker, WARNING, WHITE,
                      configure_theme, window_scale)
from .formats import COPY_ROUTE, EXACT_COPY_EXTENSIONS, IMAGES, SAME, CATEGORIES, Engines, OUTPUTS, route_for
from .options import DEFAULTS, FIELDS, inactive_fields, option_fields, validate_options
from .sizes import byte_label, can_estimate_media, estimate_media_size, probe_sizes


ROOT = Path(__file__).resolve().parents[1]


@dataclass
class Row:
    source: Input
    source_format: str
    target: str = ""
    options: Options = Options()
    status: str = "Choose format"
    result: dict | None = None
    source_bytes: int | None = None
    estimated_bytes: int | None = None
    exact_estimate: bool = False
    media_info: dict | None = None
    probe_started: bool = False
    suffix: str = field(init=False)

    def __post_init__(self):
        self.suffix = Path(self.source.name).suffix


def frame(parent, bg=PAPER):
    return tk.Frame(parent, bg=bg, highlightthickness=0)


def label(parent, text="", *, bg=PAPER, fg=INK, size=10, weight="normal", **kwargs):
    return tk.Label(parent, text=text, bg=bg, fg=fg, font=(FONT, size, weight),
                    anchor="w", borderwidth=0, **kwargs)


def short_path(path):
    path = Path(path)
    if path.is_relative_to(Path.home()):
        return str(Path("~") / path.relative_to(Path.home()))
    return str(path)


def scroll_tree(parent, style, columns, selectmode="extended"):
    wrap = frame(parent, WHITE)
    tree = ttk.Treeview(wrap, columns=columns, show="headings", style=f"{style}.Treeview",
                        selectmode=selectmode, height=5)
    scroll = ttk.Scrollbar(wrap, orient="vertical", command=tree.yview)
    tree.configure(yscrollcommand=scroll.set)
    tree.pack(side="left", expand=True, fill="both")
    scroll.pack(side="right", fill="y")
    return wrap, tree


class App:
    def __init__(self, root, paths):
        self.root = root
        self.engines = Engines()
        self.engine_unavailable = lru_cache(maxsize=256)(self.engines.unavailable)
        self.rows = {}
        self.next_id = 0
        self.output_dir = None
        self.last_output = None
        self.running = False
        self.closing = False
        self.cancel = threading.Event()
        self.events = queue.Queue()
        self.size_worker = ThreadPoolExecutor(max_workers=1, thread_name_prefix="size-probe")
        self.size_probes = {}
        self.finished = 0
        self.total = 0
        self.formats = {}
        self.blocked_formats = {}
        self.picker_key = None
        self.target_is_blocked = False
        self.control_state = None
        self.active_view = None
        self.detail_key = None
        self.detail_path = None
        self.detail_copy_timer = None
        self.search = tk.StringVar()
        self.category = tk.StringVar(value="All categories")
        self.hint = tk.StringVar()
        self.summary = tk.StringVar()
        self.dest = tk.StringVar(value="Converted beside each input")
        self.route_note = tk.StringVar()
        self.metadata = tk.StringVar()
        self.notice = ""
        self.refresh_pending = None
        root.title("File Convert")
        self.scale = window_scale(root)
        width = min(self.px(1160), root.winfo_screenwidth() - self.px(32))
        height = min(self.px(684), root.winfo_screenheight() - self.px(66))
        x = (root.winfo_screenwidth() - width) // 2
        y = max(self.px(12), (root.winfo_screenheight() - height) // 2 - self.px(14))
        root.geometry(f"{width}x{height}+{x}+{y}")
        root.minsize(min(width, self.px(940)), min(height, self.px(560)))
        root.configure(bg=PAPER)
        try:
            root.iconbitmap(default=str(ROOT / "icon.ico"))
        except tk.TclError:
            pass
        self.theme, self.theme_images = configure_theme(root, self.px)
        self.build()
        root.protocol("WM_DELETE_WINDOW", self.close)
        root.bind("<Control-o>", lambda _: self.add_files())
        root.bind("<Control-f>", lambda _: self.focus_search())
        root.bind("<Control-v>", self.paste_shortcut)
        self.files.bind("<Delete>", lambda _: self.remove_selected())
        self.files.bind("<Control-a>", self.select_all)
        self.files.bind("<Return>", lambda _: self.show_view("details"))
        self.files.bind("<<TreeviewSelect>>", lambda _: self.schedule_refresh())
        self.targets.bind("<<TreeviewSelect>>", lambda _: self.update_target())
        self.targets.bind("<Double-1>", lambda _: self.apply_target())
        self.targets.bind("<Return>", lambda _: self.apply_target())
        self.search.trace_add("write", self.schedule_refresh)
        self.category.trace_add("write", self.schedule_refresh)
        if paths:
            root.after_idle(lambda: self.add_paths(paths))
        else:
            self.refresh()

    def px(self, value):
        return round(value * self.scale)

    def button(self, parent, title, action, style="Light", **kwargs):
        return ttk.Button(parent, text=title, command=action, style=f"{style}.TButton", **kwargs)

    def build(self):
        chrome = frame(self.root, CHROME)
        chrome.pack(fill="x", pady=(0, self.px(20)))
        header = frame(chrome, CHROME)
        header.pack(fill="x", padx=self.px(22), pady=self.px(10))
        from PIL import Image, ImageTk

        height = self.px(35)
        with Image.open(ROOT / "wordmark.png") as asset:
            width = round(asset.width * height / asset.height)
            self.wordmark = ImageTk.PhotoImage(asset.resize((width, height), Image.Resampling.LANCZOS), master=header)
        label(header, "File Convert", image=self.wordmark, bg=CHROME, fg=CHROME_TEXT).pack(side="left")
        self.header_count = label(header, bg=CHROME, fg=CHROME_TEXT, size=9)
        self.header_count.pack(side="right")

        footer = frame(self.root)
        footer.pack(side="bottom", fill="x", padx=self.px(22), pady=(self.px(12), self.px(16)))
        self.bar = frame(footer, RULE)
        self.bar.configure(height=self.px(4))
        self.bar.pack(fill="x", pady=(0, self.px(9)))
        self.bar_fill = frame(self.bar, ACCENT)
        footrow = frame(footer)
        footrow.pack(fill="x")
        self.run_button = self.button(footrow, "Convert files", self.run, "Primary")
        self.run_button.pack(side="right")
        self.open_button = self.button(footrow, "Open output folder", self.open_output)
        self.open_button.pack(side="right", padx=self.px(8))
        label(footrow, textvariable=self.summary, fg=MUTED, wraplength=self.px(400),
              justify="left").pack(side="left", fill="x")

        body = frame(self.root)
        body.pack(expand=True, fill="both", padx=self.px(22))
        right = frame(body, WHITE)
        right.pack(side="right", fill="both", padx=(self.px(14), 0))
        right.configure(width=self.px(327), highlightthickness=self.px(1), highlightbackground=RULE)
        right.pack_propagate(False)
        left = frame(body)
        left.pack(side="left", expand=True, fill="both")
        self.build_queue(left)
        self.build_side_panel(right)

    def build_queue(self, left):
        label(left, "Conversion queue", size=18, weight="bold").pack(anchor="w", pady=(0, self.px(9)))
        actions = frame(left)
        actions.pack(fill="x", pady=(0, self.px(10)))
        self.add_button = self.button(actions, "Add files…", self.add_files)
        self.folder_button = self.button(actions, "Add folder…", self.add_folder)
        self.paste_button = self.button(actions, "Paste", self.paste)
        for button in (self.add_button, self.folder_button, self.paste_button):
            button.pack(side="left", padx=(0, self.px(6)))
        self.remove_button = self.button(actions, "Remove", self.remove_selected)
        self.remove_button.pack(side="right")

        columns = ("filename", "from", "to", "input_size", "output_size", "status")
        table, self.files = scroll_tree(left, "Queue", columns)
        table.pack(fill="both", expand=True)
        for key, title, width, minimum, alignment in (
            ("filename", "File", 215, 132, "w"), ("from", "From", 52, 47, "w"),
            ("to", "To", 52, 47, "w"), ("input_size", "Original size", 89, 80, "e"),
            ("output_size", "Output size", 95, 80, "e"), ("status", "Status", 106, 92, "center"),
        ):
            self.files.heading(key, text=title, anchor=alignment)
            self.files.column(key, width=self.px(width), minwidth=self.px(minimum),
                              stretch=key == "filename", anchor=alignment)
        self.files.tag_configure("alt", background=ROW_ALT)
        self.files.tag_configure("error", foreground=WARNING)
        self.files.tag_configure("done", foreground=ACCENT)
        self.empty = label(table, "Drop files here", bg=WHITE, size=20, weight="bold",
                           padx=self.px(20), pady=self.px(10))
        self.empty_help = label(table, "Add files from Explorer or paste from the clipboard",
                                bg=WHITE, fg=MUTED, size=9)
        self.empty_browse = self.button(table, "Browse files", self.add_files, "Accent")
        for area in (table, self.files, self.empty, self.empty_help):
            area.bind("<Double-1>", self.queue_double_click)
            if hasattr(area, "drop_target_register"):
                area.drop_target_register("DND_Files")
                area.dnd_bind("<<Drop>>", self.drop)
        file_detail = label(left, textvariable=self.metadata, fg=MUTED, size=9,
                            justify="left", wraplength=self.px(430), height=2)
        file_detail.pack(fill="x", pady=(self.px(4), 0))
        left.bind("<Configure>", lambda event: file_detail.configure(wraplength=max(self.px(220), event.width)))
        destrow = frame(left, RECESS)
        destrow.pack(fill="x", pady=(self.px(2), 0))
        info = frame(destrow, RECESS)
        info.pack(side="left", fill="x", expand=True, padx=self.px(10), pady=self.px(5))
        label(info, "Output folder", bg=RECESS, size=9, weight="bold").pack(anchor="w")
        label(info, textvariable=self.dest, bg=RECESS, fg=MUTED, size=9, wraplength=self.px(290),
              justify="left").pack(fill="x")
        self.choose_button = self.button(destrow, "Change…", self.choose_folder)
        self.choose_button.pack(side="right", padx=(0, self.px(6)))
        self.reset_button = self.button(destrow, "Reset", self.reset_folder)
        self.reset_button.pack(side="right", padx=(self.px(6), self.px(5)))

    def build_side_panel(self, right):
        tabs = frame(right, WHITE)
        tabs.pack(fill="x", padx=self.px(14), pady=(self.px(9), 0))
        self.view_buttons = {}
        for index, (name, title) in enumerate((("formats", "Formats"), ("details", "Details"))):
            button = self.button(tabs, title, lambda view=name: self.show_view(view), "View")
            button.grid(row=0, column=index, sticky="ew")
            tabs.columnconfigure(index, weight=1, uniform="view")
            self.view_buttons[name] = button
        self.view_marker = ViewMarker(tabs, self.px)
        self.view_marker.grid(row=1, column=0, columnspan=2, sticky="ew")

        content = frame(right, WHITE)
        content.pack(fill="both", expand=True)
        content.columnconfigure(0, weight=1)
        content.rowconfigure(0, weight=1)
        self.views = {name: frame(content, WHITE) for name in self.view_buttons}
        self.build_picker(self.views["formats"])
        self.build_details(self.views["details"])
        self.show_view("formats")

    def show_view(self, name):
        if name == self.active_view:
            return "break"
        if self.active_view:
            self.view_buttons[self.active_view].configure(style="View.TButton")
            self.views[self.active_view].grid_remove()
        self.active_view = name
        self.view_buttons[name].configure(style="ViewActive.TButton")
        self.views[name].grid(row=0, column=0, sticky="nsew")
        self.view_marker.move_to(self.view_buttons[name])
        if name == "details":
            self.update_details(self.files.selection())
        return "break"

    def build_details(self, parent):
        panel = frame(parent, WHITE)
        panel.pack(fill="both", expand=True, padx=self.px(14), pady=self.px(13))
        self.detail_title = label(panel, bg=WHITE, size=14, weight="bold",
                                  wraplength=self.px(278), justify="left")
        self.detail_title.pack(fill="x")
        self.detail_status = label(panel, bg=ROW_ALT, fg=MUTED, size=9, weight="bold",
                                   padx=self.px(7), pady=self.px(2))
        self.detail_status.pack(anchor="w", pady=(self.px(4), self.px(11)))
        actions = frame(panel, WHITE)
        actions.pack(side="bottom", fill="x", pady=(self.px(8), 0))
        self.detail_open = self.button(actions, "Open folder", lambda: self.open_output(
            self.detail_path.parent if self.detail_path else None))
        self.detail_open.pack(side="left")
        self.detail_copy = self.button(actions, "Copy path", self.copy_detail_path)
        self.detail_copy.pack(side="right")
        wrap = frame(panel, WHITE)
        wrap.pack(fill="both", expand=True)
        self.detail_content = tk.Text(wrap, bg=WHITE, fg=INK, relief="flat", borderwidth=0,
                                      highlightthickness=0, wrap="word", font=(FONT, 10),
                                      height=5, cursor="arrow", padx=0, pady=0,
                                      spacing1=self.px(2), spacing3=self.px(3))
        self.detail_content.tag_configure("field", foreground=MUTED, font=(FONT, 9, "bold"))
        scroll = ttk.Scrollbar(wrap, orient="vertical", command=self.detail_content.yview)
        self.detail_content.configure(yscrollcommand=scroll.set)
        self.detail_content.pack(side="left", fill="both", expand=True)
        scroll.pack(side="right", fill="y")

    def copy_detail_path(self):
        if self.detail_path:
            self.root.clipboard_clear()
            self.root.clipboard_append(str(self.detail_path))
            self.reset_copy_feedback()
            self.detail_copy.configure(text="Copied")
            self.detail_copy_timer = self.root.after(1400, self.reset_copy_feedback)

    def reset_copy_feedback(self):
        if self.detail_copy_timer is not None:
            self.root.after_cancel(self.detail_copy_timer)
            self.detail_copy_timer = None
            self.detail_copy.configure(text="Copy path")

    def update_details(self, selection):
        key = selection[0] if len(selection) == 1 else None
        row = self.rows.get(key)
        report = (row.result or {}) if row else {}
        fingerprint = ((key, row.target, row.status, row.source_bytes, row.estimated_bytes, id(row.result))
                       if row else (None, len(selection), len(self.rows)))
        if fingerprint == self.detail_key:
            return
        self.detail_key = fingerprint
        self.reset_copy_feedback()
        self.detail_content.configure(state="normal")
        self.detail_content.delete("1.0", "end")
        self.detail_path = None
        if row:
            self.detail_title.configure(text=row.source.name)
            self.detail_status.configure(text=row.status,
                                         fg=ACCENT if row.status == "Converted" else
                                         WARNING if row.status in ("Failed", "Blocked") else MUTED)
            converted = row.status == "Converted" and report.get("output")
            self.detail_path = Path(converted) if converted else row.source.path

            def write_field(title, value):
                if value:
                    self.detail_content.insert("end", title + "\n", "field")
                    self.detail_content.insert("end", value + "\n\n")

            source_path = row.source.path
            display_source = short_path(source_path) if source_path else "Clipboard"
            for title, field_name in (("Error", "error"), ("Decoder warnings", "decoder_messages")):
                message = report.get(field_name)
                if message and source_path:
                    source = str(source_path)
                    message = message.replace(repr(source)[1:-1], display_source).replace(source, display_source)
                write_field(title, message)
            write_field("Source", display_source)
            write_field("Original size", byte_label(row.source_bytes))
            if row.target:
                extension = (row.suffix or "No extension") if row.target == SAME else f".{row.target}"
                write_field("Output format", extension)
            if converted:
                write_field("Output", short_path(converted))
                write_field("Output size", byte_label(report.get("bytes")))
            elif row.estimated_bytes is not None:
                write_field("Expected output size", ("" if row.exact_estimate else "≈ ") +
                            byte_label(row.estimated_bytes))
        else:
            title = f"{len(selection)} files selected" if selection else "File details"
            self.detail_title.configure(text=title)
            self.detail_status.configure(text="")
            self.detail_content.insert("end", "Select one file to see its source, format, and result."
                                       if self.rows else "Add a file to the queue to see its details.")
        self.detail_content.configure(state="disabled")
        self.detail_open.configure(state="normal" if self.detail_path else "disabled")
        self.detail_copy.configure(state="normal" if self.detail_path else "disabled")

    def build_picker(self, right):
        panel = frame(right, WHITE)
        panel.pack(expand=True, fill="both", padx=self.px(14), pady=self.px(10))
        label(panel, "Output format", bg=WHITE, size=14, weight="bold").pack(anchor="w")
        label(panel, textvariable=self.hint, bg=WHITE, fg=MUTED, size=9,
              wraplength=self.px(280), justify="left").pack(fill="x", pady=(self.px(4), 0))
        filterbar = frame(panel, WHITE)
        filterbar.pack(fill="x", pady=(self.px(10), self.px(6)))
        label(filterbar, "Find an extension or name", bg=WHITE, fg=MUTED, size=9).pack(anchor="w")
        self.searchbox = ttk.Entry(filterbar, textvariable=self.search, font=(FONT, 10))
        self.searchbox.pack(fill="x", pady=(self.px(5), self.px(8)))
        self.searchbox.bind("<Down>", self.focus_first_target)
        self.searchbox.bind("<Return>", self.focus_first_target)
        ttk.Combobox(filterbar, state="readonly", textvariable=self.category,
                     values=("All categories", *CATEGORIES), width=17).pack(side="left")
        self.format_count = label(filterbar, bg=WHITE, fg=MUTED, size=9)
        self.format_count.pack(side="right")
        lower = frame(panel, WHITE)
        lower.pack(side="bottom", fill="x")
        self.route_message = label(lower, textvariable=self.route_note, bg=WHITE, fg=MUTED, size=9,
                                   height=3, wraplength=self.px(281), justify="left")
        self.route_message.pack(fill="x", pady=(0, self.px(3)))
        target_actions = frame(lower, WHITE)
        target_actions.pack(fill="x")
        self.apply_button = self.button(target_actions, "Apply format", self.apply_target)
        self.apply_button.pack(side="left", fill="x", expand=True)
        self.options_button = self.button(target_actions, "Options…", self.open_options)
        self.options_button.pack(side="right", padx=(self.px(6), 0))
        table, self.targets = scroll_tree(panel, "Target", ("ext", "name"), "browse")
        table.pack(fill="both", expand=True)
        self.targets.heading("ext", text="Extension", anchor="w")
        self.targets.heading("name", text="Format", anchor="w")
        self.targets.column("ext", width=self.px(82), minwidth=self.px(75), stretch=False)
        self.targets.column("name", width=self.px(176), stretch=True)
        self.targets.tag_configure("alt", background=ROW_ALT)
        self.targets.tag_configure("blocked", foreground=MUTED)
        self.no_targets = label(table, "No matching formats", bg=WHITE, fg=MUTED)

    def select_all(self, _event):
        self.files.selection_set(self.files.get_children())
        return "break"

    def focus_search(self):
        self.show_view("formats")
        self.searchbox.focus_set()
        self.searchbox.selection_range(0, "end")

    def focus_first_target(self, _event):
        if children := self.targets.get_children():
            self.targets.selection_set(children[0])
            self.targets.focus(children[0])
            self.targets.focus_set()
        return "break"

    def scope(self):
        return list(self.files.selection() or self.rows)

    def schedule_refresh(self, *_):
        if self.refresh_pending is None:
            self.refresh_pending = self.root.after_idle(self.refresh)

    def refresh(self):
        if self.refresh_pending is not None:
            self.root.after_cancel(self.refresh_pending)
            self.refresh_pending = None
        scope = self.scope()
        if self.output_dir is None:
            self.dest.set("Converted beside each input" if all(row.source.path for row in self.rows.values())
                          else r"Files: Converted beside input · Clipboard: Documents\Converted")
        self.header_count.configure(text=f"{len(self.rows)} " + ("file" if len(self.rows) == 1 else "files"))
        count = len(scope)
        selected = bool(self.files.selection())
        source_kinds = {(self.rows[key].source_format, self.rows[key].suffix.lower()) for key in scope}
        types = tuple(sorted({source for source, _ in source_kinds}))
        if not scope:
            hint = "Add files to see compatible formats."
        else:
            hint = f"{count} selected" if selected else f"All {count} files"
            hint += "  ·  " + ((f".{types[0]}" if types[0] else "no extension")
                               if len(types) == 1 else "mixed inputs")
        self.hint.set(hint)
        query = self.search.get().strip().lower().lstrip(".")
        category = self.category.get()
        key = (frozenset(source_kinds), query, category)
        if key != self.picker_key:
            self.picker_key = key
            self.refresh_formats(types, source_kinds, query, category)
        if self.rows:
            self.empty.place_forget()
            self.empty_help.place_forget()
            self.empty_browse.place_forget()
        else:
            self.empty.place(relx=.5, rely=.37, anchor="center")
            self.empty_help.place(relx=.5, rely=.48, anchor="center")
            self.empty_browse.place(relx=.5, rely=.63, anchor="center")
        self.update_controls()

    def refresh_formats(self, types, source_kinds, query, category):
        current = self.targets.selection()
        offset = self.targets.yview()[0]
        if children := self.targets.get_children():
            self.targets.delete(*children)
        self.formats.clear()
        self.blocked_formats.clear()
        blocked = []
        reveal_blocked = bool(query) or category != "All categories"
        for fmt in OUTPUTS:
            if category != "All categories" and fmt.category != category:
                continue
            if query and query not in " ".join((fmt.ext, fmt.name.lower(), *fmt.aliases)):
                continue
            routes = [route_for(source, fmt.ext) for source in types]
            if any(route is None for route in routes):
                if reveal_blocked:
                    blocked.append((fmt, self.incompatible_note(types, fmt.ext)))
                continue
            missing = next((reason for source, route in zip(types, routes)
                            if (reason := self.engine_unavailable(route, source, fmt.ext))), None)
            if missing:
                if reveal_blocked:
                    blocked.append((fmt, missing))
                continue
            tag = ("alt",) if len(self.formats) % 2 else ()
            self.formats[fmt.ext] = routes
            self.targets.insert("", "end", iid=fmt.ext, values=(f".{fmt.ext}", fmt.name), tags=tag)
        same_routes = [self.format_route(source, suffix, SAME)[1] for source, suffix in sorted(source_kinds)]
        same_query = query and any(text.startswith(query) for text in ("same format", "keep input format"))
        same_fallback = len(types) > 1 or any(route == COPY_ROUTE for route in same_routes)
        suffix_match = any(query == suffix.lstrip(".") for _, suffix in source_kinds)
        if source_kinds and (same_query or (same_fallback and (not query or suffix_match))):
            self.formats[SAME] = list(dict.fromkeys(same_routes))
            self.targets.insert("", "end", iid=SAME, values=("Same", "Keep each input format"))
        for fmt, reason in blocked:
            self.blocked_formats[fmt.ext] = reason
            self.targets.insert("", "end", iid=fmt.ext, values=(f".{fmt.ext}", fmt.name), tags=("blocked",))
        if current and self.targets.exists(current[0]):
            self.targets.selection_set(current[0])
            self.targets.focus(current[0])
            self.targets.yview_moveto(offset)
        total = len(self.formats) + len(self.blocked_formats)
        self.format_count.configure(text=f"{total} " + ("format" if total == 1 else "formats"))
        if total:
            self.no_targets.place_forget()
        else:
            self.no_targets.configure(text="No shared format" if len(types) > 1 and not query else "No matching formats")
            self.no_targets.place(relx=.5, rely=.54, anchor="center")

    def paint(self, key):
        row = self.rows[key]
        tags = ("alt",) if self.files.index(key) % 2 else ()
        if row.status in ("Failed", "Blocked"):
            tags += ("error",)
        elif row.status == "Converted":
            tags += ("done",)
        extension = row.suffix
        output_extension = (extension or "None") if row.target == SAME else f".{row.target}" if row.target else "—"
        output_bytes = (row.result or {}).get("bytes")
        measured = output_bytes is not None
        size = output_bytes if measured else row.estimated_bytes
        size_text = byte_label(size)
        if not measured and size is not None and not row.exact_estimate:
            size_text = f"≈ {size_text}"
        self.files.item(key, values=(row.source.name, extension or "None", output_extension,
                                     byte_label(row.source_bytes), size_text, row.status), tags=tags)

    def refresh_size(self, key):
        row = self.rows[key]
        row.estimated_bytes = None
        row.exact_estimate = False
        if not row.target:
            return
        target, route = self.row_route(row, row.target)
        if route is None:
            return
        if copies_original(row.source_format, target, route, row.options):
            row.estimated_bytes = row.source_bytes
            row.exact_estimate = True
        elif route.engine == "media" and can_estimate_media(target, row.options):
            if row.media_info is not None:
                row.estimated_bytes = estimate_media_size(target, row.options, row.media_info)
            elif row.source.path and self.engines.ffprobe and not row.probe_started:
                row.probe_started = True
                future = self.size_worker.submit(probe_sizes, self.engines.ffprobe, row.source.path)
                if not self.size_probes:
                    self.root.after(100, self.read_size_probes)
                self.size_probes[future] = key

    def read_size_probes(self):
        for future, key in tuple(self.size_probes.items()):
            if not future.done():
                continue
            del self.size_probes[future]
            if key in self.rows and not future.cancelled() and not self.closing:
                self.rows[key].media_info = future.result()
                self.refresh_size(key)
                self.paint(key)
        if self.size_probes and not self.closing:
            self.root.after(100, self.read_size_probes)

    def incompatible_note(self, sources, target):
        if target == "txt" and any(source in IMAGES for source in sources):
            return "Image to TXT requires OCR to extract words."
        if len(sources) == 1:
            source = f".{sources[0]}" if sources[0] else "an extensionless file"
            return f"No conversion from {source} to .{target}."
        return f".{target} is unavailable for some selected files."

    def update_target(self):
        chosen = next(iter(self.targets.selection()), "")
        scope = self.files.selection() or self.rows
        blocked = self.blocked_formats.get(chosen)
        routes = self.formats.get(chosen, [])
        notes = list(dict.fromkeys(route.note for route in routes))
        warnings = list(dict.fromkeys(route.warning for route in routes if route.warning))
        color = MUTED
        if blocked:
            note, color = blocked, WARNING
        elif warnings:
            note, color = warnings[0], LIMITATION
        elif chosen == SAME and len(notes) > 1:
            note = "Keeps each extension. Files without a writer are copied unchanged."
        elif notes:
            note = notes[0] if len(notes) == 1 else "Conversion details vary by source."
        elif scope and self.formats:
            note = "Pick a format to see its options."
        else:
            note = ""
        self.route_note.set(note)
        self.route_message.configure(fg=color)
        if self.target_is_blocked != bool(blocked):
            self.target_is_blocked = bool(blocked)
            self.theme.map("Target.Treeview", background=[("selected", BLOCKED_SELECTION if blocked else SELECTION)],
                           foreground=[("selected", MUTED if blocked else INK)])
        self.apply_button.configure(text=f"Apply to {len(scope)}" if len(scope) > 1 else "Apply format",
                                    state="normal" if chosen in self.formats and scope and not self.running
                                    else "disabled")
        target = "" if self.running else self.options_target(scope)
        available = target and self.selection_options(scope, target)
        text = f"{target.upper()} options…" if available and target != SAME else "Options…"
        self.options_button.configure(text=text, state="normal" if available else "disabled")

    def update_controls(self):
        selection = self.files.selection()
        ready = 0
        if self.running:
            self.summary.set("Canceling batch…" if self.cancel.is_set() else
                             f"Processed {self.finished} of {self.total}")
        elif self.rows:
            counts = {"ready": 0, "awaiting format": 0, "converted": 0, "need attention": 0}
            for row in self.rows.values():
                if row.status == "Converted":
                    counts["converted"] += 1
                    continue
                ready += bool(row.target)
                if row.status in ("Failed", "Blocked"):
                    counts["need attention"] += 1
                elif row.status == "Choose format":
                    counts["awaiting format"] += 1
                elif row.status in ("Ready", "Canceled"):
                    counts["ready"] += 1
            parts = [f"{count} {name}" for name, count in counts.items() if count]
            self.summary.set(self.notice or "  ·  ".join(parts))
            if self.total and (counts["ready"] or counts["awaiting format"]):
                self.finished = self.total = 0
                self.update_progress()
        else:
            self.summary.set(self.notice or "Ctrl+O to add files   ·   Ctrl+V to paste")
            if self.total:
                self.finished = self.total = 0
                self.update_progress()
        if len(selection) == 1:
            row = self.rows[selection[0]]
            report = row.result or {}
            if report.get("error"):
                value = "Conversion failed. Select Details for the error."
            elif report.get("decoder_messages"):
                value = "Created with decoder warnings. Select Details to review them."
            elif report.get("output") and row.status == "Converted":
                value = short_path(report["output"])
            else:
                value = short_path(row.source.path) if row.source.path else row.source.name
            self.metadata.set(value)
        elif selection:
            self.metadata.set(f"{len(selection)} files selected")
        else:
            self.metadata.set("")
        canceling = self.running and self.cancel.is_set()
        state = (self.running, canceling, ready, bool(self.last_output), bool(self.output_dir), bool(selection))
        if state != self.control_state:
            self.control_state = state
            self.run_button.configure(
                text="Cancel batch" if self.running else
                (f"Convert {ready} {'file' if ready == 1 else 'files'}" if ready else "Convert files"),
                state="normal" if (self.running or ready) and not canceling else "disabled")
            self.open_button.configure(state="normal" if self.last_output else "disabled")
            for button in (self.add_button, self.folder_button, self.paste_button, self.choose_button):
                button.configure(state="disabled" if self.running else "normal")
            self.reset_button.configure(state="normal" if self.output_dir and not self.running else "disabled")
            self.remove_button.configure(state="normal" if selection and not self.running else "disabled")
        if self.active_view == "details":
            self.update_details(selection)
        self.update_target()

    def add_files(self):
        if not self.running:
            self.add_paths(filedialog.askopenfilenames(parent=self.root, title="Add input files"))

    def add_folder(self):
        if not self.running:
            path = filedialog.askdirectory(parent=self.root, title="Add files from a folder")
            if path:
                self.add_paths([path])

    def drop(self, event):
        if not self.running:
            self.add_paths(event.widget.tk.splitlist(event.data))
        return event.action

    def add_paths(self, paths):
        if not paths:
            return
        try:
            self.add_sources(scan_inputs(paths, include_all=True))
        except (ValueError, OSError) as exc:
            self.notice = str(exc)
            self.refresh()

    def add_sources(self, inputs):
        known = {row.source.path.resolve() for row in self.rows.values() if row.source.path}
        added = []
        self.notice = ""
        for item in inputs:
            if item.path:
                key_path = item.path.resolve()
                if key_path in known:
                    continue
                known.add(key_path)
            key = str(self.next_id)
            self.next_id += 1
            try:
                ext = item.format()
            except OSError as exc:
                self.notice = str(exc)
                continue
            self.rows[key] = Row(item, ext, source_bytes=item.size())
            self.files.insert("", "end", iid=key)
            self.paint(key)
            added.append(key)
        if added:
            extensions = {self.rows[key].source_format for key in added}
            grouped = len(extensions) == 1 or any(
                all(route_for(ext, fmt.ext) for ext in extensions) for fmt in OUTPUTS
            )
            self.files.selection_set(added if grouped else added[:1])
            self.files.focus(added[0])
            self.files.see(added[0])
        self.refresh()

    def remove_selected(self):
        if not self.running:
            self.notice = ""
            for key in self.files.selection():
                del self.rows[key]
                self.files.delete(key)
            self.refresh()

    def paste_shortcut(self, event):
        if isinstance(event.widget, (tk.Entry, tk.Text, ttk.Entry, ttk.Combobox)):
            return None
        self.paste()
        return "break"

    def paste(self):
        if self.running:
            return
        from PIL import Image, ImageGrab

        try:
            content = ImageGrab.grabclipboard()
            if isinstance(content, list):
                self.add_paths(content)
                return
            if isinstance(content, Image.Image):
                output = BytesIO()
                content.save(output, format="PNG")
                self.add_sources([Input(f"Clipboard image {self.next_id + 1}.png", payload=output.getvalue())])
                return
            text = self.root.clipboard_get()
        except (tk.TclError, OSError):
            self.notice = "Clipboard has no readable file, image, or text."
            self.update_controls()
            return
        candidates = [line.strip().strip('"') for line in text.splitlines() if line.strip()]
        try:
            if candidates and all(Path(item).is_absolute() and Path(item).exists() for item in candidates):
                self.add_paths(candidates)
                return
        except OSError:
            pass
        if text:
            self.paste_text(text)
        else:
            self.notice = "Clipboard is empty."
            self.update_controls()

    def dialog(self, title, width=420):
        window = tk.Toplevel(self.root)
        window.title(title)
        window.transient(self.root)
        window.configure(bg=PAPER)
        x = min(self.root.winfo_rootx() + self.px(50), window.winfo_screenwidth() - self.px(width + 28))
        y = self.root.winfo_rooty() + self.px(65)
        window.geometry(f"+{max(x, 0)}+{max(y, 0)}")
        window.minsize(self.px(width), 1)
        window.resizable(False, False)
        window.grab_set()
        contents = frame(window)
        contents.pack(fill="both", expand=True, padx=self.px(18), pady=self.px(16))
        return window, contents

    def paste_text(self, text):
        window, body = self.dialog("Paste text")
        label(body, "Source format", size=11, weight="bold").pack(anchor="w")
        source = ttk.Combobox(body, state="readonly", values=("txt", "md", "csv", "tsv",
                                                             "json", "jsonl", "yaml", "html"))
        source.current(0)
        source.pack(fill="x", pady=(self.px(5), self.px(10)))
        preview = tk.Text(body, height=6, width=40, bg=WHITE, fg=INK, wrap="word", font=(MONO, 9))
        preview.insert("1.0", text[:1500])
        preview.configure(state="disabled")
        preview.pack(fill="both", pady=(0, self.px(10)))

        def add():
            self.add_sources([Input(f"Clipboard text {self.next_id + 1}.{source.get()}",
                                    payload=text.encode("utf-8"))])
            window.destroy()

        self.button(body, "Add to queue", add, "Accent").pack(side="right")
        source.focus_set()
        window.bind("<Return>", lambda _: add())
        window.bind("<Escape>", lambda _: window.destroy())

    def apply_target(self):
        if self.refresh_pending:
            self.refresh()
        chosen = self.targets.selection()
        if self.running or not chosen or chosen[0] not in self.formats:
            return "break"
        self.notice = ""
        for key in self.scope():
            row = self.rows[key]
            if row.target == chosen[0] and row.status == "Converted":
                continue
            if row.target != chosen[0]:
                row.options = DEFAULTS
                row.target = chosen[0]
            row.status = "Ready"
            row.result = None
            self.refresh_size(key)
            self.paint(key)
        self.update_controls()
        return "break"

    def choose_folder(self):
        path = filedialog.askdirectory(parent=self.root, title="Choose output folder",
                                       initialdir=self.output_dir or Path.home())
        if path:
            self.output_dir = Path(path)
            self.dest.set(short_path(self.output_dir))
            self.update_controls()

    def reset_folder(self):
        self.output_dir = None
        self.refresh()

    def open_output(self, path=None):
        if path or self.last_output:
            try:
                os.startfile(path or self.last_output)
            except OSError as exc:
                self.notice = str(exc)
                self.update_controls()

    def queue_double_click(self, event):
        if not self.rows:
            if event.widget is self.files and self.files.identify_region(event.x, event.y) in {"heading", "separator"}:
                return
            self.add_files()
            return "break"
        if event.widget is not self.files:
            return
        key = self.files.identify_row(event.y)
        if not key:
            return
        row = self.rows[key]
        report = row.result or {}
        if report.get("error"):
            messagebox.showerror(row.source.name, report["error"], parent=self.root)
        elif report.get("decoder_messages"):
            messagebox.showwarning(row.source.name, report["decoder_messages"], parent=self.root)
        elif row.status == "Converted" and report.get("output"):
            self.open_output(Path(report["output"]).parent)
        elif not self.running:
            self.open_options([key], row.target)

    def row_route(self, row, target):
        return self.format_route(row.source_format, row.suffix.lower(), target)

    def format_route(self, source, suffix, target):
        if target == SAME:
            target = source
            if suffix in EXACT_COPY_EXTENSIONS:
                return target, COPY_ROUTE
        route = route_for(source, target)
        if source == target and self.engine_unavailable(route, source, target):
            route = COPY_ROUTE
        return target, route

    def options_target(self, keys):
        chosen = next(iter(self.targets.selection()), "")
        if chosen:
            return chosen if chosen in self.formats else ""
        targets = {self.rows[key].target for key in keys}
        return targets.pop() if len(targets) == 1 else ""

    def selection_options(self, keys, target):
        if not keys or not target:
            return {}
        kinds = {(self.rows[key].source_format, self.rows[key].suffix.lower()) for key in keys}
        pairs = [(source, *self.format_route(source, suffix, target)) for source, suffix in sorted(kinds)]
        if any(route is None for _, _, route in pairs) or all(route == COPY_ROUTE for _, _, route in pairs):
            return {}
        fields = [
            option_fields(source, resolved, route, self.engines)
            if route != COPY_ROUTE else {"copy": FIELDS["copy"]}
            for source, resolved, route in pairs
        ]
        return {name: setting for name, setting in fields[0].items()
                if all(other.get(name) == setting for other in fields[1:])}

    def open_options(self, keys=None, requested=None):
        if self.refresh_pending:
            self.refresh()
        keys = keys or self.scope()
        if requested is None:
            requested = self.options_target(keys)
        if self.running or not (settings := self.selection_options(keys, requested)):
            return
        rows = [self.rows[key] for key in keys]
        starting_options = [row.options if row.target == requested else DEFAULTS for row in rows]
        targets = [self.row_route(row, requested)[0] for row in rows]
        target = targets[0]
        title = target.upper() if all(item == target for item in targets) else "Same format"
        ordered = ("Video", "Audio", "Output", "Source", "Pages", "Layout", "File")
        groups = {group: {} for group in ordered}
        for name, setting in settings.items():
            groups["File" if setting.group == "Recovery" else setting.group][name] = setting
        tabbed = len(settings) > 12
        window, body = self.dialog(f"{title} options", width=540 if tabbed else 460)
        label(body, f"{title} options", size=15, weight="bold").pack(anchor="w")
        selection = rows[0].source.name if len(rows) == 1 else f"{len(rows)} files selected"
        label(body, selection, fg=MUTED, size=9, wraplength=self.px(420), justify="left").pack(
            anchor="w", pady=(self.px(2), self.px(12)))

        fields = {}
        panels = ttk.Notebook(body) if tabbed else frame(body)
        panels.pack(fill="x")
        for group, entries in groups.items():
            if not entries:
                continue
            panel = frame(panels)
            if tabbed:
                panels.add(panel, text=group, padding=(self.px(10), self.px(8)))
            else:
                panel.pack(fill="x", pady=(0, self.px(6)))
                label(panel, group, size=10, weight="bold").pack(anchor="w", pady=(0, self.px(4)))
            for name, setting in entries.items():
                fields[name] = self.option_control(panel, name, setting, starting_options, target)
        if "width" in fields:
            help_text = ("GIF defaults to 15 fps and up to 960 px wide."
                         if target == "gif" and "fps" in fields
                         else "Leave dimensions blank to keep the source size.")
            label(body, help_text + " Enter both to set the maximum size.", fg=MUTED, size=9,
                  wraplength=self.px(495 if tabbed else 415),
                  justify="left").pack(fill="x", pady=(self.px(6), 0))
        if target == "jpg":
            label(body, "Lower quality usually produces a smaller JPEG.", fg=MUTED, size=9).pack(
                fill="x", pady=(self.px(6), 0))
        if "sheet" in fields:
            label(body, "Choose a worksheet for workbooks with multiple sheets.",
                  fg=MUTED, size=9, wraplength=self.px(390), justify="left").pack(fill="x", pady=(6, 0))

        def update_states(*_):
            copy = "copy" in fields and fields["copy"][0].get() == "On"
            codec = fields["audio_codec"][0].get() if "audio_codec" in fields else "Mixed"
            choices = fields["audio_codec"][2] if "audio_codec" in fields else {}
            inactive = inactive_fields(target, {"audio_codec": choices.get(codec)}) if codec != "Mixed" else set()
            if "video_bitrate" in fields and fields["video_bitrate"][0].get().strip() not in ("", "Mixed"):
                inactive.add("quality")
            for name, (_, widget, choices, _) in fields.items():
                if (copy and name != "copy") or name in inactive:
                    state = "disabled"
                else:
                    state = "readonly" if choices else "normal"
                widget.configure(state=state)

        for controlling in ("copy", "audio_codec", "video_bitrate"):
            if controlling in fields:
                fields[controlling][0].trace_add("write", update_states)
        update_states()

        def reset():
            for name, (variable, _, choices, _) in fields.items():
                default = getattr(DEFAULTS, name)
                variable.set(next((label for label, value in choices.items() if value == default),
                                  "" if default is None else str(default)))

        def save():
            try:
                changes = {}
                for name, (variable, widget, choices, initial) in fields.items():
                    value = variable.get().strip()
                    if value == initial or str(widget.cget("state")) == "disabled":
                        continue
                    setting = settings[name]
                    if choices:
                        changes[name] = choices[value]
                    elif not value:
                        changes[name] = getattr(DEFAULTS, name)
                    else:
                        parse = {"integer": int, "number": float}.get(setting.kind, str)
                        try:
                            changes[name] = parse(value)
                        except ValueError as exc:
                            raise ValueError(f"Enter a valid value for {setting.label.lower()}.") from exc
                replacements = []
                for row, starting in zip(rows, starting_options, strict=True):
                    values = vars(starting) | changes
                    resolved_target, route = self.row_route(row, requested)
                    if values["copy"]:
                        values = vars(DEFAULTS) | {"copy": True}
                        route = COPY_ROUTE
                    if changes.get("video_bitrate"):
                        values["quality"] = DEFAULTS.quality
                    if "audio_codec" in changes:
                        for name in inactive_fields(resolved_target, values):
                            values[name] = getattr(DEFAULTS, name)
                    options = Options(**values)
                    validate_options(row.source_format, resolved_target, route, options)
                    if reason := self.engines.unavailable(route, row.source_format, resolved_target, options):
                        raise ValueError(reason)
                    replacements.append(options)
            except (ValueError, LookupError) as exc:
                messagebox.showerror("Check the options", str(exc), parent=window)
                return
            for key, row, options in zip(keys, rows, replacements, strict=True):
                if row.target != requested or row.options != options:
                    row.target = requested
                    row.options = options
                    row.status = "Ready"
                    row.result = None
                    self.refresh_size(key)
                    self.paint(key)
            window.destroy()
            self.update_controls()

        actions = frame(body)
        actions.pack(fill="x", pady=(self.px(13), 0))
        self.button(actions, "Reset defaults", reset).pack(side="left")
        action = "Apply settings" if any(row.target != requested for row in rows) else "Save options"
        self.button(actions, action, save, "Accent").pack(side="right")
        first_widget = next(iter(fields.values()))[1]
        first_widget.focus_set()
        window.bind("<Return>", lambda _: save())
        window.bind("<Escape>", lambda _: window.destroy())

    def option_control(self, parent, name, setting, starting_options, target):
        line = frame(parent)
        line.pack(fill="x", pady=self.px(3))
        label(line, setting.label).pack(side="left", padx=(0, self.px(7)))
        values = {getattr(options, name) for options in starting_options}
        choices = {}
        if setting.kind == "choice":
            display = {"h264": "H.264", "h265": "H.265", "none": "No audio",
                       "pcm16": "PCM 16-bit", "pcm24": "PCM 24-bit", "float32": "PCM float 32-bit",
                       "fast": "Fast", "medium": "Medium", "veryfast": "Very fast", "slow": "Slow"}
            choices = {display.get(value, value.upper() if name.endswith("_codec") else value.capitalize()): value
                       for value in setting.choices}
            automatic = setting.describe(name, target).get("automatic")
            default_label = next((key for key, value in choices.items() if value == automatic), None)
            if name == "preset":
                default_label = "Fast"
            elif name == "delimiter":
                default_label = "Tab" if target == "tsv" else "Comma"
            choices = {f"Default ({default_label})" if default_label else "Default": None, **choices}
        elif setting.kind == "toggle":
            choices = {"Off": False, "On": True}
        value = next(iter(values))
        initial = "Mixed" if len(values) > 1 else next((key for key, option in choices.items() if option == value),
                                                        "" if value is None else str(value))
        variable = tk.StringVar(value=initial)
        if choices:
            choices_for_widget = ("Mixed", *choices) if initial == "Mixed" else tuple(choices)
            widget = ttk.Combobox(line, textvariable=variable, values=choices_for_widget, state="readonly", width=17)
        else:
            widget = ttk.Entry(line, textvariable=variable, width=19)
        widget.pack(side="right")
        return variable, widget, choices, initial

    def update_progress(self):
        if self.total and self.finished:
            self.bar_fill.place(relwidth=self.finished / self.total, relheight=1)
        else:
            self.bar_fill.place_forget()

    def run(self):
        if self.running:
            self.cancel.set()
            self.run_button.state(["disabled"])
            self.summary.set("Canceling batch…")
            return
        keys = [key for key, row in self.rows.items() if row.target and row.status != "Converted"]
        if not keys:
            return
        self.notice = ""
        self.cancel.clear()
        self.running = True
        self.finished, self.total = 0, len(keys)
        self.update_progress()
        clipboard_dir = Path.home() / "Documents" / "Converted"
        requests = []
        for key in keys:
            row = self.rows[key]
            requests.append(Request(row.source, row.target, row.options, row.source_format))
            row.status = "Queued"
            row.result = None
            self.paint(key)
        self.update_controls()

        def work():
            try:
                items = list(plan(requests, self.engines, self.output_dir, clipboard_dir=clipboard_dir))
                for index, item in enumerate(items):
                    if item.error:
                        self.events.put((keys[index], item.report()))
                execute(items, self.engines, cancel=self.cancel,
                        progress=lambda index, result: self.events.put((keys[index], result)))
            except Exception as exc:
                self.events.put((None, {"error": str(exc)}))
            finally:
                self.events.put((None, {}))

        threading.Thread(target=work, daemon=True).start()
        self.root.after(40, self.drain)

    def drain(self):
        # A report burst may take several event-loop turns. Each turn leaves time for input and paint.
        deadline = monotonic() + .008
        changed = False
        delay = 1
        for _ in range(96):
            try:
                key, report = self.events.get_nowait()
            except queue.Empty:
                delay = 35
                break
            changed = True
            if key is None:
                if report:
                    self.notice = report["error"]
                    for row_key, row in self.rows.items():
                        if row.status in ("Queued", "Running"):
                            row.status = "Failed"
                            row.result = report
                            self.paint(row_key)
                    continue
                self.running = False
                self.update_progress()
                if self.closing:
                    self.root.destroy()
                    return
                self.refresh()
                return
            row = self.rows[key]
            status = report["status"]
            row.status = status.capitalize()
            row.result = report
            if report.get("source_bytes") is not None:
                row.source_bytes = report["source_bytes"]
            if status != "running":
                self.finished += 1
            if status == "converted":
                self.last_output = Path(report["output"]).parent
            self.paint(key)
            if monotonic() >= deadline:
                break
        if changed:
            self.update_progress()
            self.update_controls()
        self.root.after(delay, self.drain)

    def close(self):
        self.view_marker.cancel()
        self.reset_copy_feedback()
        self.size_worker.shutdown(wait=False, cancel_futures=True)
        if self.running:
            self.closing = True
            self.cancel.set()
        else:
            self.root.destroy()


def open_app(paths):
    if os.name == "nt":
        ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("MarinoLinic.FileConvert")
    try:
        from tkinterdnd2 import TkinterDnD
        root = TkinterDnD.Tk()
    except (ImportError, tk.TclError):
        root = tk.Tk()
    App(root, paths)
    root.mainloop()
    return 0
