# Genera assets/icon.png y assets/icon.ico: el icono de pixellectura con una terminal pegada.
# Uso: python packaging/icon.py  (necesita Pillow)
from pathlib import Path
from PIL import Image, ImageDraw

DARK, PAPER, GREEN, YELLOW, RED = "#1c1915", "#f3ecdf", "#0f6b3c", "#e6a317", "#d4533b"
U = 8  # rejilla de 32x32 celdas a 256 px

img = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
d = ImageDraw.Draw(img)


def cell(x0, y0, x1, y1, color):  # celdas inclusivas
    d.rectangle([x0 * U, y0 * U, (x1 + 1) * U - 1, (y1 + 1) * U - 1], fill=color)


d.rounded_rectangle([0, 0, 255, 255], radius=24, fill=DARK)
# pixellectura (app/icon.svg al doble de resolución)
cell(6, 6, 21, 25, PAPER)
cell(10, 10, 17, 11, DARK)
cell(10, 14, 17, 15, GREEN)
cell(10, 18, 13, 19, DARK)
cell(22, 10, 27, 15, YELLOW)
cell(24, 16, 27, 19, RED)
# terminal: hueco oscuro para separarla de la hoja, marco claro, prompt ">_"
cell(14, 20, 29, 29, DARK)
cell(15, 21, 28, 28, PAPER)
cell(16, 24, 27, 27, DARK)
for x, y in [(17, 24), (18, 25), (17, 26)]:
    cell(x, y, x, y, YELLOW)
cell(20, 26, 23, 26, GREEN)
cell(26, 22, 27, 22, RED)

out = Path(__file__).resolve().parent.parent / "assets"
out.mkdir(exist_ok=True)
img.save(out / "icon.png")
img.save(out / "icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
