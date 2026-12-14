import glob, os, sys
from PIL import Image

out = r"c:\Users\Administrator\Documents\trae_projects\R3PRO2\r3rust\out\preview"
files = sorted(glob.glob(os.path.join(out, "*.ppm")))
names = [os.path.splitext(os.path.basename(f))[0] for f in files]
# 逐个转 PNG（便于单独放大查看）
for f in files:
    p = os.path.splitext(f)[0] + ".png"
    if not os.path.exists(p):
        Image.open(f).save(p)

# 联系表：每张缩到 160x240，4x4 一格，一张表 16 个场景，便于整体扫异常布局。
cols, rows, tw, th = 4, 4, 160, 240
per = cols * rows
sheets = []
for s in range((len(files) + per - 1) // per):
    chunk = files[s * per:(s + 1) * per]
    sheet = Image.new("RGB", (cols * tw, rows * th), (24, 24, 24))
    for i, f in enumerate(chunk):
        im = Image.open(f).resize((tw, th), Image.BILINEAR)
        sheet.paste(im, ((i % cols) * tw, (i // cols) * th))
    p = os.path.join(out, "sheet{}.png".format(s + 1))
    sheet.save(p)
    sheets.append(p)
print(len(files), "scenes,", len(sheets), "sheets")
for p in sheets:
    print(p)
print("\n".join(names))
