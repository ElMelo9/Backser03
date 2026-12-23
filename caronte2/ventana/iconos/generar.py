"""Dibuja los iconos de CaronteSync a partir de los trazos del boceto.

Uso: python3 generar.py   (necesita cairosvg y Pillow)
Crea caronte.ico y, para la bandeja, bandeja/<estado>_<cuadro>_<tamaño>.png
"""
import io
import cairosvg
from PIL import Image

NUBE = '<path d="M10.5 17a4.5 4.5 0 0 1 .4-9A6.4 6.4 0 0 1 22.8 9.3 3.9 3.9 0 0 1 23 17z" fill="#FFFFFF"/>'


def svg(marca="", fondo="#1D5FD8", barca="#F5B233", giro=0):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 34 34"><rect width="32" height="32" rx="7" fill="{fondo}"/>
<g transform="rotate({giro} 16 24)">{NUBE}<path d="M4 20h24l-5 7H9z" fill="{barca}"/></g>{marca}</svg>'''


def circulo(color, dentro):
    return f'<circle cx="25" cy="25" r="8.5" fill="{color}"/>{dentro}'


def trazo(d, color, ancho=2.5, extra=""):
    return f'<path d="{d}" stroke="{color}" stroke-width="{ancho}" fill="none" {extra}/>'


def flecha(y, op):
    return circulo("#FFFFFF", trazo("M25 30v-9M21 24.5l4-4 4 4", "#0B1430", extra=f'transform="translate(0 {y})" opacity="{op}"'))


ESTADOS = {
    "bien": [svg()],
    "copiando": [svg(flecha(y, op), giro=g) for y, op, g in
                 ((4, .5, -5), (2, 1, -3), (0, 1, 0), (-1, 1, 3), (-2, 1, 5), (-4, .5, 3), (6, 0, 0), (5, .3, -3))],
    "espera": [svg(circulo("#FFD166", trazo("M25 20v5.5l3.5 2", "#0B1430")))],
    "error": [svg(circulo("#D92D20", trazo("M25 20v6M25 28.2v2", "#FFFFFF", 2.8)))],
    "detenido": [svg(circulo("#0B1430", trazo("M22 22l6 6M28 22l-6 6", "#FFFFFF")), "#7A869C", "#D5DBE6")],
}


def png(s, n):
    # Se dibuja al cuádruple y se reduce: los trazos finos quedan más limpios.
    grande = Image.open(io.BytesIO(cairosvg.svg2png(s.encode(), output_width=n * 4, output_height=n * 4))).convert("RGBA")
    return grande.resize((n, n), Image.LANCZOS)


if __name__ == "__main__":
    entero = svg().replace("0 0 34 34", "0 0 32 32")
    tamanos = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    imagenes = [png(entero, n) for n in tamanos]
    imagenes[-1].save("caronte.ico", sizes=[(n, n) for n in tamanos], append_images=imagenes[:-1])
    imagenes[-1].save("caronte.png")
    for estado, cuadros in ESTADOS.items():
        for i, s in enumerate(cuadros):
            for n in (16, 20, 24, 32):     # 100, 125, 150 y 200 % de escala
                png(s, n).save(f"bandeja/{estado}_{i}_{n}.png")
