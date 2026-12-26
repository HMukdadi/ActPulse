"""Builds the app icon, tray icons and installer pictures from the ActPulse logo.
Run from the project root, then: npx tauri icon assets/icon-source.png"""
from PIL import Image, ImageDraw, ImageFont

logo = Image.open("assets/actpulse-logo.webp").convert("RGBA")
top = logo.crop((0, 0, logo.width, 690))  # the mark, without the name
mark = top.crop(top.getbbox())
full = logo.crop(logo.getbbox())


def fit(image, width, height):
    out = image.copy()
    out.thumbnail((width, height), Image.LANCZOS)
    return out


def icon_source():
    """The logo on a dark rounded tile, so it shows on light and dark taskbars."""
    tile = Image.new("L", (4096, 4096))
    ImageDraw.Draw(tile).rounded_rectangle([0, 0, 4095, 4095], radius=900, fill=255)
    canvas = glow(1024, 1024)
    canvas.putalpha(tile.resize((1024, 1024), Image.LANCZOS))
    place(canvas, mark.resize((900, round(mark.height * 900 / mark.width)), Image.LANCZOS), (512, 512))
    canvas.save("assets/icon-source.png")


def glow(width, height):
    """The app's dark background with its blue, purple and teal light."""
    base = Image.new("RGBA", (width, height), (18, 22, 42, 255))
    reach = max(width, height) * 0.6
    for (x, y), color in [((0, 0), (59, 79, 208)), ((width, height * 0.35), (123, 63, 184)), ((width * 0.4, height), (15, 127, 143))]:
        spot = Image.radial_gradient("L").point(lambda v: max(0, 170 - v))
        spot = spot.resize((round(reach * 2), round(reach * 2)))
        layer = Image.new("RGBA", (width, height))
        layer.paste(Image.new("RGBA", spot.size, color + (255,)), (round(x - reach), round(y - reach)), spot)
        base.alpha_composite(layer)
    return base


def place(canvas, image, center):
    canvas.alpha_composite(image, (round(center[0] - image.width / 2), round(center[1] - image.height / 2)))


def installer():
    side = glow(164, 314)
    place(side, fit(full, 148, 200), (82, 130))
    side.convert("RGB").save("src-tauri/installer/sidebar.bmp")
    header = glow(150, 57)
    place(header, fit(mark, 54, 45), (33, 28))
    font = ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", 18)
    draw = ImageDraw.Draw(header)
    draw.text((65, 28), "Act", font=font, fill=(255, 255, 255, 255), anchor="lm")
    draw.text((65 + draw.textlength("Act", font=font), 28), "Pulse", font=font, fill=(10, 230, 200, 255), anchor="lm")
    header.convert("RGB").save("src-tauri/installer/header.bmp")


def tray_mark():
    """A heavier version of the logo (play triangle and pulse) that stays clear at tray size."""
    k = 8  # drawn large, then reduced for smooth edges
    mask = Image.new("L", (64 * k, 64 * k))
    draw = ImageDraw.Draw(mask)

    def stroke(points, width):
        scaled = [(x * k, y * k) for x, y in points]
        draw.line(scaled, fill=255, width=width * k, joint="curve")
        r = width * k / 2
        for x, y in scaled:
            draw.ellipse([x - r, y - r, x + r, y + r], fill=255)

    triangle = [(5, 17), (26, 32), (5, 47)]
    draw.polygon([(x * k, y * k) for x, y in triangle], fill=255)
    stroke(triangle + triangle[:1], 8)
    stroke([(26, 32), (33, 32), (38, 11), (47, 53), (52, 32), (58, 32)], 8)
    draw.ellipse([52 * k, 26 * k, 64 * k, 38 * k], fill=255)

    stops = [(0, (24, 190, 130)), (26, (10, 205, 250)), (43, (115, 75, 230)), (64, (232, 70, 140))]
    colors = Image.new("RGBA", mask.size)
    paint = ImageDraw.Draw(colors)
    for px in range(mask.width):
        x = px / k
        (x0, c0), (x1, c1) = next(pair for pair in zip(stops, stops[1:]) if x <= pair[1][0])
        t = (x - x0) / (x1 - x0)
        paint.line([(px, 0), (px, mask.height)], fill=tuple(round(u + (v - u) * t) for u, v in zip(c0, c1)) + (255,))
    colors.putalpha(mask)
    return colors.resize((64, 64), Image.LANCZOS)


def tray():
    base = tray_mark()
    bold = lambda size: ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", size)

    def badge(image, fill, text, color, size):
        draw = ImageDraw.Draw(image)
        draw.ellipse([27, 27, 63, 63], fill=fill)
        draw.text((45, 44.5), text, font=bold(size), fill=color, anchor="mm")
        return image

    base.save("src-tauri/icons/tray/0.png")
    for n in range(1, 10):
        badge(base.copy(), (217, 45, 32, 255), str(n), (255, 255, 255, 255), 31).save(f"src-tauri/icons/tray/{n}.png")
    badge(base.copy(), (217, 45, 32, 255), "9+", (255, 255, 255, 255), 24).save("src-tauri/icons/tray/9plus.png")
    badge(base.convert("LA").convert("RGBA"), (227, 179, 65, 255), "!", (22, 22, 22, 255), 31).save("src-tauri/icons/tray/off.png")

icon_source()
installer()
tray()
