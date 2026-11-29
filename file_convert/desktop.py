"""Windows DPI and visual styles for the native desktop window."""

import ctypes
import os
import tkinter as tk
from time import monotonic
from tkinter import ttk


INK = "#1b2c24"
MUTED = "#50645a"
PAPER = "#f0eee7"
WHITE = "#fffefa"
RULE = "#c9d3c8"
RECESS = "#e7ede3"
ROW_ALT = "#f4f6f0"
SELECTION = "#d8eadc"
BLOCKED_SELECTION = "#e8e9e3"
ACCENT = "#226747"
WARNING = "#9b3038"
LIMITATION = "#815717"
CHROME = "#162e25"
CHROME_TEXT = "#dce8dd"
FONT = "Segoe UI"
MONO = "Cascadia Mono"


def window_scale(root):
    dpi = 0
    if os.name == "nt":
        get_dpi = getattr(ctypes.windll.user32, "GetDpiForWindow", None)
        if get_dpi:
            dpi = get_dpi(ctypes.c_void_p(root.winfo_id()))
    if dpi:
        root.tk.call("tk", "scaling", dpi / 72)
        return dpi / 96
    return root.winfo_fpixels("1i") / 96


def allows_animation():
    if os.name != "nt":
        return False
    enabled = ctypes.c_int()
    get_client_area_animation = 0x1042
    return bool(ctypes.windll.user32.SystemParametersInfoW(
        get_client_area_animation, 0, ctypes.byref(enabled), 0
    ) and enabled.value)


class ViewMarker(tk.Canvas):
    """A bounded transition between view buttons in a fixed-height strip."""

    def __init__(self, parent, px):
        super().__init__(parent, height=px(4), bg=WHITE, highlightthickness=0,
                         takefocus=False, borderwidth=0)
        self.segment = self.create_rectangle(0, 0, 0, px(3), fill=ACCENT, width=0)
        self.active = None
        self.timer = None
        self.reduced_motion = not allows_animation()
        self.bind("<Configure>", self.realign)

    def move_to(self, button):
        if self.active is button:
            return
        was_active = self.active is not None
        self.active = button
        self.cancel()
        target = self.target()
        if self.reduced_motion or not was_active or not self.winfo_ismapped():
            self.draw(*target)
            return
        left, _, right, _ = self.coords(self.segment)
        start = monotonic()

        def tick():
            progress = min(1., (monotonic() - start) / .15)
            ease = 1 - (1 - progress) ** 3
            self.draw(left + (target[0] - left) * ease, right + (target[1] - right) * ease)
            self.timer = self.after(16, tick) if progress < 1 else None

        tick()

    def target(self):
        width = self.winfo_width()
        center = width // 2
        return (center, width) if self.active.grid_info()["column"] else (0, center)

    def draw(self, left, right):
        self.coords(self.segment, left, 0, right, self.winfo_reqheight() - 1)

    def realign(self, _event=None):
        if self.active is not None:
            self.cancel()
            self.draw(*self.target())

    def cancel(self):
        if self.timer is not None:
            self.after_cancel(self.timer)
            self.timer = None


def configure_theme(root, px):
    style = ttk.Style(root)
    style.theme_use("vista" if "vista" in style.theme_names() else "clam")
    style.configure(".", font=(FONT, 10), foreground=INK)
    for field in ("TEntry", "TCombobox"):
        style.configure(field, padding=(px(8), px(5)), foreground=INK, fieldbackground=WHITE,
                        background=RECESS, bordercolor=RULE, lightcolor=WHITE, darkcolor=WHITE)
        style.map(field, bordercolor=[("focus", ACCENT)],
                  fieldbackground=[("readonly", WHITE)],
                  selectbackground=[("readonly", SELECTION)], selectforeground=[("readonly", INK)])
    style.configure("TNotebook", background=PAPER, bordercolor=RULE, borderwidth=0)
    tab_padding = (px(13), px(7))
    style.configure("TNotebook.Tab", padding=tab_padding, font=(FONT, 10),
                    background=RECESS, bordercolor=RULE, lightcolor=RECESS, darkcolor=RECESS)
    style.map("TNotebook.Tab", padding=[("selected", tab_padding)], background=[("selected", WHITE)],
              lightcolor=[("selected", WHITE), ("!selected", RECESS)])
    style.configure("Vertical.TScrollbar", background=RULE, troughcolor=ROW_ALT, bordercolor=ROW_ALT,
                    lightcolor=RULE, darkcolor=RULE, arrowcolor=MUTED, arrowsize=px(12))
    style.map("Vertical.TScrollbar", background=[("active", "#a6b9a8")])

    images = []
    neutral = (RECESS, RECESS)
    for name, foreground, colors in (
        ("Light", INK, ((WHITE, RULE), (ROW_ALT, "#83a189"), (SELECTION, "#83a189"),
                        (WHITE, ACCENT), neutral)),
        ("Accent", WHITE, ((ACCENT, ACCENT), ("#1a593b", "#1a593b"), ("#124c32", "#124c32"),
                           (ACCENT, "#759d7f"), neutral)),
        ("Primary", INK, (("#f0cc73", "#be9b49"), ("#f5d78a", "#a78231"), ("#e5bb57", "#a78231"),
                          ("#f0cc73", ACCENT), neutral)),
        ("View", MUTED, (neutral, (ROW_ALT, RULE), (SELECTION, RULE), (ROW_ALT, ACCENT), neutral)),
        ("ViewActive", ACCENT, ((SELECTION, SELECTION), (SELECTION, "#83a189"), (ROW_ALT, ACCENT),
                               (SELECTION, ACCENT), neutral)),
    ):
        view = name.startswith("View")
        images.extend(button_layout(root, style, name, colors, px))
        style.configure(f"{name}.TButton", foreground=foreground, padding=(px(12), px(6 if view else 7)),
                        font=(FONT, 10, "bold" if name in {"Primary", "ViewActive"} else "normal"))
        style.map(f"{name}.TButton", foreground=[("disabled", MUTED)])

    heading_surface = tk.PhotoImage(width=2, height=2, master=root)
    heading_surface.put(RECESS, to=(0, 0, 2, 2))
    images.append(heading_surface)
    style.element_create("FileConvert.Heading.surface", "image", heading_surface, sticky="nsew")
    for name, row_height in (("Queue", 34), ("Target", 29)):
        tree = f"{name}.Treeview"
        style.configure(tree, background=WHITE, fieldbackground=WHITE, foreground=INK,
                        bordercolor=RULE, lightcolor=WHITE, darkcolor=WHITE, relief="flat",
                        font=(FONT, 10), rowheight=px(row_height))
        style.configure(f"{tree}.Heading", font=(FONT, 9, "bold"),
                        background=RECESS, foreground=INK, bordercolor=RECESS,
                        lightcolor=RECESS, darkcolor=RECESS, padding=(px(7), px(7)))
        style.layout(f"{tree}.Heading", [("FileConvert.Heading.surface", {"sticky": "nsew", "children": [
            ("Treeheading.padding", {"sticky": "nsew", "children": [
                ("Treeheading.text", {"sticky": "we"}),
            ]}),
        ]})])
        style.map(tree, background=[("selected", SELECTION)], foreground=[("selected", INK)])
        style.map(f"{tree}.Heading", background=[("active", RECESS)])
    return style, images


def button_layout(root, style, name, colors, px):
    from PIL import Image, ImageDraw, ImageTk

    # Nine-slice borders render at the monitor's device scale.
    dim = px(20)
    factor = 4
    radius = px(5)
    snapshots = []
    for fill, outline in colors:
        image = Image.new("RGBA", (dim * factor, dim * factor))
        brush = ImageDraw.Draw(image)
        brush.rounded_rectangle((0, 0, dim * factor - 1, dim * factor - 1), radius=radius * factor,
                                fill=fill, outline=outline, width=max(factor, px(1) * factor))
        image = image.resize((dim, dim), Image.Resampling.LANCZOS)
        snapshots.append(ImageTk.PhotoImage(image, master=root))
    normal, hover, pressed, focused, disabled = snapshots
    surface = f"{name}.Button.surface"
    style.element_create(surface, "image", normal, ("disabled", disabled), ("pressed", pressed),
                         ("focus", focused), ("active", hover), border=radius + 1, sticky="nsew")
    style.layout(f"{name}.TButton", [(surface, {"sticky": "nsew", "children": [
        ("Button.padding", {"sticky": "nsew", "children": [("Button.label", {"sticky": "nsew"})]}),
    ]})])
    return snapshots
