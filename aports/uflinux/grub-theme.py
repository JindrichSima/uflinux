"""Build GRUB's native widgets from the same artwork as UFlinux Setup."""
from io import BytesIO
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
import sys

from PIL import Image, ImageDraw, ImageFont

# width, height, row, spacing, icon, body, small, heading, hero, footer
SIZES = {
    "compact": (592, 448, 40, 6, 20, 16, 14, 21, 44, 46),
    "normal": (740, 620, 54, 9, 24, 18, 16, 26, 76, 66),
    "large": (1480, 1240, 108, 18, 48, 36, 32, 52, 152, 132),
}
ICONS = {
    "desktop": '<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M7 21h10"/>',
    "terminal": '<rect x="2" y="4" width="20" height="16" rx="2"/><path d="m6 9 3 3-3 3m6 0h5"/>',
    "debug": '<rect x="6" y="6" width="12" height="15" rx="6"/><path d="m8 3 2 3m6-3-2 3M6 12h12M3 8l3 2m15-2-3 2M2 14h4m12 0h4M3 20l4-3m14 3-4-3"/>',
    "advanced": '<path d="M2 6h11m5 0h4M2 12h4m5 0h11M2 18h10m5 0h5"/><circle cx="15.5" cy="6" r="2.5"/><circle cx="8.5" cy="12" r="2.5"/><circle cx="14.5" cy="18" r="2.5"/>',
    "firmware": '<circle cx="12" cy="12" r="3"/><path d="M10 2h4l1 3 3-1 3 3-1 3 2 1v3l-3 1 1 3-3 3-3-1-1 2h-3l-1-3-3 1-3-3 1-3-2-1v-3l3-1-1-3 3-3 3 1z"/>',
    "memory": '<rect x="2" y="6" width="20" height="12" rx="2"/><path d="M6 10v4m4-4v4m4-4v4m4-4v4M5 18v2m5-2v2m5-2v2m4-2v2"/>',
}


def raster(svg, size):
    png = subprocess.check_output(["rsvg-convert", "-w", str(size), "-h", str(size)], input=svg)
    return Image.open(BytesIO(png)).convert("RGBA")


def row(out, name, height, selected):
    # GRUB stretches the centre and edges of nine-slice boxes. The east
    # edge includes the chevron at exactly the rendered content height.
    w, h = 3 * height, height
    r, left, right = h // 5, h // 2, h
    image = Image.new("RGBA", (w, h))
    draw = ImageDraw.Draw(image)
    draw.rounded_rectangle((0, 0, w-1, h-1), r, "#3584e4" if selected else "#333337")
    if selected:
        x, y, d = w-h//2, h//2, h//8
        draw.line([(x-d, y-d), (x, y), (x-d, y+d)], "white", max(2, h//17))
    xs, ys = (0, left, w-right, w), (0, r, h-r, h)
    for j, names in enumerate((("nw", "n", "ne"), ("w", "c", "e"), ("sw", "s", "se"))):
        for i, part in enumerate(names):
            image.crop((xs[i], ys[j], xs[i+1], ys[j+1])).save(out / f"{name}-{part}.png")


def wordmark(logo, bold, height, gap):
    # Crop the font's side bearings and baseline padding so the visible
    # lettering and leaf share a centre, independent of GRUB's text metrics.
    font = ImageFont.truetype(bold, round(height * 0.64))
    left, top, right, bottom = font.getbbox("UFlinux")
    text = Image.new("RGBA", (right - left, bottom - top))
    ImageDraw.Draw(text).text((-left, -top), "UFlinux", font=font, fill="white")
    text = text.crop(text.getbbox())
    mark = Image.new("RGBA", (height + gap + text.width, height))
    mark.alpha_composite(raster(logo, height))
    mark.alpha_composite(text, (height + gap, (height - text.height) // 2))
    return mark


def layout(out, logo, bold, size):
    w, h, row_h, gap, icon, body, small, title, hero, foot = SIZES[size]
    radius = 48 if size == "large" else 24
    panel = Image.new("RGBA", (w, h))
    draw = ImageDraw.Draw(panel)
    draw.rounded_rectangle((0, 0, w-1, h-1), radius, "#222226", "#46464a")
    draw.line((0, h-foot, w, h-foot), "#414145")
    panel.save(out / f"{size}.png")
    brand = wordmark(logo, bold, hero, 2 * gap)
    brand.save(out / f"{size}-wordmark.png")
    arrows = raster(b'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">'
                    b'<path d="M8 23V9m-5 5 5-5 5 5m11-5v14m-5-5 5 5 5-5" '
                    b'stroke="#78ceff" stroke-width="2.5" fill="none"/></svg>', small*2)
    arrows.save(out / f"{size}-arrows.png")
    for kind in ("row", "focus"):
        row(out, f"{size}-{kind}", row_h, kind == "focus")
    for page in ("main", "advanced"):
        for count in range(2, 7):
            widgets = ['desktop-image: "ivy.jpg"', 'desktop-image-scale-method: "crop"',
                       'title-text: ""', 'terminal-font: "Ubuntu Sans Mono Regular 16"']

            def widget(kind, x, y, width, height, **props):
                widgets.append(f"+ {kind} {{\n  left = 50%{x-w//2:+}\n  top = 50%{y-h//2:+}\n"
                               f"  width = {width}\n  height = {height}")
                for key, value in props.items():
                    widgets.append(f'  {key} = "{value}"')
                widgets.append("}")

            def label(text, x, y, width, font, align="center", color="#ffffff", **kwargs):
                widget("label", x, y, width, int(font.split()[-1])*3//2, text=text, font=f"Ubuntu Sans {font}",
                       align=align, color=color, **kwargs)

            if page == "main":
                label("Starting in %d s", w//2, small, w//2-small-4, f"Bold {small}",
                      "right", "#78ceff", id="__timeout__")
            menu_h = count*(row_h+gap)-gap
            content = hero + title + 4*gap + menu_h
            # Leave a gap above the footer even with all six recovery entries.
            y = min((h - content)//2, h - foot - content - 2*gap)
            heading_y = y + hero + gap
            widget("image", (w - brand.width) // 2, (heading_y - brand.height) // 2,
                   brand.width, brand.height, file=f"{size}-wordmark.png")
            label("Choose how to start" if page == "main" else "Advanced options",
                  0, heading_y, w, f"Bold {title}")
            margin = w//11
            pad = 2*(row_h//5)
            widget("boot_menu", margin, y+content-menu_h, w-2*margin, menu_h,
                   item_font=f"Ubuntu Sans Regular {body}", selected_item_font=f"Ubuntu Sans Bold {body}",
                   item_color="#ffffff", selected_item_color="#ffffff", icon_width=icon, icon_height=icon,
                   item_icon_space=small, item_padding=0, item_height=row_h-pad, item_spacing=gap+pad,
                   item_pixmap_style=f"{size}-row-*.png", selected_item_pixmap_style=f"{size}-focus-*.png")
            keys = [("↑ ↓", "Move"), ("Enter", "Select"), ("e", "Edit"), ("c", "Command line")]
            if page == "advanced":
                keys.insert(2, ("Esc", "Back"))
            # One box per hint so proportional lettering stays aligned.
            units = [len(k)+len(v)+5 for k, v in keys]
            x = small
            for (key, action), unit in zip(keys, units):
                width = (w-2*small)*unit//sum(units)
                split = (2+len(key))*width//unit
                top = h-(foot+small+4)//2
                if action == "Move":
                    widget("image", x+split-2*small, h-foot//2-small, 2*small, 2*small,
                           file=f"{size}-arrows.png")
                else:
                    label(key, x, top, split, f"Bold {small}", "right", "#78ceff")
                label(action, x+split+small//2, top, width-split, f"Regular {small}", "left")
                x += width
            # GRUB paints siblings in reverse declaration order.
            widget("image", 0, 0, w, h, file=f"{size}.png")
            (out / f"{size}-{page}-{count}.txt").write_text("\n".join(widgets)+"\n")


def build(out, wallpaper, logo, fonts):
    # GRUB consumes PF2 bitmaps. Keep static instances out of the system font path.
    with TemporaryDirectory() as tmp:
        for family, style, weight in (("UbuntuSans", "Regular", 450),
                                      ("UbuntuSans", "Bold", 650),
                                      ("UbuntuSansMono", "Regular", 400)):
            with TTFont(fonts / f"{family}.ttf", recalcTimestamp=False) as face:
                axes = {"wght": weight}
                if family == "UbuntuSans":
                    axes["wdth"] = 100
                instantiateVariableFont(face, axes, inplace=True)
                # FreeType reads the bold bit when grub-mkfont creates the PF2 name.
                if style == "Bold":
                    face["head"].macStyle |= 1
                    face["OS/2"].fsSelection = (face["OS/2"].fsSelection | 32) & ~64
                face.save(Path(tmp) / f"{family}-{style}.ttf")
        render(out, wallpaper, logo, Path(tmp))


def render(out, wallpaper, logo, fonts):
    (out / "icons").mkdir(parents=True, exist_ok=True)
    ivy = Image.open(wallpaper).convert("RGB")
    ivy.thumbnail((1600, 1200))
    tint = Image.linear_gradient("L").rotate(-45, expand=True).crop((92, 92, 270, 270))
    tint = tint.resize(ivy.size).point(lambda n: 76 + n*0.32)
    Image.composite(Image.new("RGB", ivy.size, "#051315"), ivy, tint).save(out / "ivy.jpg", quality=86)
    for name, paths in ICONS.items():
        svg = ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" '
               'stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">'+paths+'</svg>')
        raster(svg.encode(), 48).save(out / "icons" / f"{name}.png")
    commands = ["set ui_ready=1", 'set gfxterm_font="Ubuntu Sans Mono Regular 16"', "export gfxterm_font"]

    def font(name, size, source):
        family = "Ubuntu Sans Mono" if name.startswith("UbuntuMono") else "Ubuntu Sans"
        subprocess.run(["grub-mkfont", "-n", family, "-s", str(size), "-r", "0x20-0x7e",
                        "-o", out / name, source], check=True)
        style = "Bold" if "-Bold-" in name else "Regular"
        expected = f"{family} {style} {size}".encode() + b"\0"
        if expected not in (out / name).read_bytes():
            raise ValueError(f"{name} does not advertise {expected!r}")
        commands.append(f"if [ -f $ui/{name} ]; then\n"
                        f"    if loadfont $ui/{name}; then true; else set ui_ready=0; fi\n"
                        "else set ui_ready=0; fi")

    font("UbuntuMono-Regular-16.pf2", 16,
         fonts / "UbuntuSansMono-Regular.ttf")
    for weight in ("Regular", "Bold"):
        indices = (5, 6, 7) if weight == "Bold" else (5, 6)
        for px in sorted({v[i] for v in SIZES.values() for i in indices}):
            font(f"Ubuntu-{weight}-{px}.pf2", px, fonts / f"UbuntuSans-{weight}.ttf")
    for module in ("all_video", "png", "jpeg", "gfxmenu", "gfxterm"):
        commands.append(f"if insmod {module}; then true; else set ui_ready=0; fi")
    (out / "fonts.cfg").write_text("\n".join(commands)+"\n")
    for size in SIZES:
        layout(out, logo.read_bytes(), fonts / "UbuntuSans-Bold.ttf", size)


if __name__ == "__main__":
    build(*map(Path, sys.argv[1:]))
