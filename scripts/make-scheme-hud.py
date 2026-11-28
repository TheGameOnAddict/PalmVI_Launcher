"""Regenerate the two-resolution HUD sprites and the optional review sheet."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont, ImageFilter, ImageOps
import argparse
import runpy

root = Path(__file__).resolve().parents[1]
factor, backing = 3, 2
width, full_height, short_height = 368, 149, 90
compact_width, compact_height = 112, 44
coral = (255, 168, 175, 255)
mint = (138, 226, 202, 255)
light = (242, 242, 252, 255)
muted = (176, 184, 207, 255)
edge = (67, 69, 91, 248)
fonts = {}

def make_review(sprites, output):
    # Sprites come from the actual Windows compositor test, including the
    # assigned controls and palette; display them at their reference HUD size.
    proofs = Image.open(sprites).convert("RGBA")
    canvas = Image.new("RGB", (900, 472), (24,26,39))
    d = ImageDraw.Draw(canvas)
    def title(size, bold=False):
        face="JosefinSans-Bold.ttf" if bold else "JosefinSans-SemiBold.ttf"
        return ImageFont.truetype(str(root/"fonts"/face),size)
    d.text((28,24),"PalmVI",font=title(16,True),fill=coral[:3])
    d.text((28,49),"Control schemes",font=title(33,True),fill=light[:3])
    images=[Image.open(root/"data"/name).convert("RGB") for name in ("marina.jpg","bridge.jpg")]
    for row, (label, top, tile_h, source_y, logical_h) in enumerate((
        ("While playing",127,86,0,compact_height),
        ("After switching schemes",263,181,compact_height,full_height),
    )):
        d.text((28,top-24),label,font=title(16,True),fill=muted[:3])
        for col in range(2):
            left=28+col*428
            tile=ImageOps.fit(images[col],(416,tile_h),centering=(0.50,0.55 if row else 0.43))
            tile=Image.blend(tile,Image.new("RGB",tile.size,(33,27,45)),0.50).convert("RGBA")
            region=(col*width*backing,source_y*backing,(col+1)*width*backing,(source_y+logical_h)*backing)
            art=proofs.crop(region).resize((width,logical_h),Image.Resampling.LANCZOS)
            tile.alpha_composite(art,((tile.width-width)//2,(tile.height-logical_h)//2))
            mask=Image.new("L",tile.size)
            ImageDraw.Draw(mask).rounded_rectangle((0,0,tile.width-1,tile.height-1),14,fill=255)
            canvas.paste(tile,(left,top),mask)
            d.rounded_rectangle((left,top,left+415,top+tile_h-1),14,outline=edge[:3])
    canvas.save(output,optimize=True)

args=argparse.ArgumentParser(description=__doc__)
args.add_argument("--review",nargs=2,metavar=("RENDERED_SPRITES","OUTPUT"))
options=args.parse_args()
if options.review:
    make_review(*options.review)
    raise SystemExit


def font(size, bold=False):
    key = size, bold
    if key not in fonts:
        face = "JosefinSans-Bold.ttf" if bold else "JosefinSans-SemiBold.ttf"
        fonts[key] = ImageFont.truetype(str(root / "fonts" / face), round(size * factor))
    return fonts[key]


def coords(values):
    return tuple(round(v*factor) for v in values)


def rounded(draw, box, radius, fill, outline=None):
    draw.rounded_rectangle(coords(box), radius=round(radius*factor), fill=fill,
                           outline=outline, width=factor)


def text_at(draw, xy, value, size, color, bold=False, anchor="lm"):
    draw.text(coords(xy), value, font=font(size, bold), fill=color, anchor=anchor)


def icon(draw, scheme, x, y, scale, color):
    def pt(u,v):
        return coords((x+u*scale, y+v*scale))
    def circle(cx,cy,r,fill=None,outline=None,weight=1):
        draw.ellipse((*pt(cx-r, cy-r), *pt(cx+r, cy+r)), fill=fill, outline=outline,
                     width=max(1,round(weight*scale*factor)))
    def stroke(points, weight):
        points_px=[pt(u,v) for u,v in points]
        draw.line(points_px, fill=color, width=round(weight*scale*factor), joint="curve")
        for u,v in points:
            circle(u,v,weight/2,color)
    if scheme == 0:
        circle(2,-9,2.55,color)
        stroke([(1,-4),(-2,2),(2,6),(4,11)],2.7)
        stroke([(-2,2),(-4.5,7.7),(-7.5,10.6)],2.6)
        stroke([(1,-4),(4.9,-0.3),(8.3,0.7)],2.25)
        stroke([(0,-4),(-4.4,-2),(-6.4,1.8)],2.2)
    else:
        circle(0,0,10.4,outline=color,weight=2.35)
        circle(0,0.5,2.9,color)
        stroke([(-8.6,-3.4),(-3.6,-2.2),(0,0.6),(3.6,-2.2),(8.6,-3.4)],2.0)
        stroke([(0,1.8),(0,8.9)],2.1)


def surface(w, h, box, radius):
    # Per-pixel alpha remains transparent to the game; colored light is
    # baked into the panel so it never needs to capture the game surface.
    im = Image.new("RGBA", (w*factor, h*factor))
    mask = Image.new("L", im.size)
    ImageDraw.Draw(mask).rounded_rectangle(coords(box), radius=radius*factor, fill=255)
    shadow = mask.filter(ImageFilter.GaussianBlur(2*factor)).point(lambda a: a*0.38)
    im.putalpha(shadow)
    gradient = Image.new("RGBA", im.size)
    d = ImageDraw.Draw(gradient)
    for px in range(w*factor):
        t=px/(w*factor)
        col=(round(27+13*t),round(30+3*t),round(45+5*t),242)
        d.line((px,0,px,h*factor), fill=col)
    im.paste(gradient,(0,0),mask)
    d=ImageDraw.Draw(im)
    rounded(d,box,radius,None,edge)
    return im,d


def draw_compact(scheme):
    w,h=compact_width,compact_height
    im,d=surface(w,h,(3,3,w-3,h-4),14)
    icon(d,scheme,24,21,.83,coral)
    text_at(d,(43,22.5),["Walking","Driving"][scheme],15,light,True)
    return im.resize((w*backing,h*backing),Image.Resampling.LANCZOS)


def draw_expanded(scheme, hints):
    h = full_height if hints else short_height
    im,d=surface(width,h,(4,3,width-4,h-4),16)
    text_at(d,(20,23),"Control scheme",16.5,light,True)
    text_at(d,(186,23),"Previous",12.5,muted)
    text_at(d,(285,23),"Next",12.5,muted)
    rounded(d,(16,40,352,79),12,(22,25,38,251),edge)
    for number,label in enumerate(("Walking","Driving")):
        x=19+number*166
        selected=number==scheme
        if selected:
            rounded(d,(x,43,x+163,76),9,(82,58,74,255),(120,80,94,255))
        icon(d,number,x+30,59.5,.8,coral if selected else muted)
        text_at(d,(x+51,61),label,17,light if selected else muted,True)
        if selected:
            d.ellipse(coords((x+146,57,x+151,62)),fill=mint)
    if hints:
        d.line(coords((20,87,348,87)),fill=edge,width=factor)
        for index,label in enumerate([("Aim / interact","Shoot","Interact"),
                                      ("Brake / reverse","Accelerate","Exit vehicle")][scheme]):
            text_at(d,(68+116*index,130),label,13.4,light,anchor="mm")
    return im.resize((width*backing,h*backing),Image.Resampling.LANCZOS)


compact=Image.new("RGBA",(compact_width*backing,compact_height*backing*2))
panels=Image.new("RGBA",(width*backing*2,full_height*backing*2))
for scheme in range(2):
    compact.paste(draw_compact(scheme),(0,compact_height*backing*scheme))
    for hints in (False,True):
        panels.paste(draw_expanded(scheme,hints),(int(hints)*width*backing,scheme*full_height*backing))
compact.save(root/"data/scheme-hud.png",optimize=True)
panels.save(root/"data/scheme-hints.png",optimize=True)

# Each cell stores independent outline, paper and ink coverage. Use the same
# virtual-key names as the in-game icon generator.
key_name = runpy.run_path(str(root/"scripts/make-keycap-shapes.py"))["key_name"]
short = {"mouse_left_click":"LMB", "mouse_right_click":"RMB", "mouse_middle":"MMB",
         "backspace":"BACK", "left":"LEFT", "right":"RIGHT", "down":"DOWN", "up":"UP"}
cw,ch=60,24
masks=Image.new("L",(16*cw*backing,(2*16+1)*ch*backing))
font_path=str(root/"fonts/JosefinSans-Bold.ttf")
for vk in range(256):
    name=key_name(vk)
    name=short.get(name,name.upper())
    for small in (False,True):
        label=Image.new("L",(cw*factor,ch*factor))
        draw=ImageDraw.Draw(label)
        size=(15 if small else 17)*factor
        available=(30 if small else 48)*factor
        while True:
            face=ImageFont.truetype(font_path,size)
            if draw.textlength(name,font=face)<=available:
                break
            size-=1
        draw.text(coords((cw/2,ch/2)),name,font=face,fill=255,anchor="mm")
        cell=label.resize((cw*backing,ch*backing),Image.Resampling.LANCZOS)
        masks.paste(cell,(vk%16*cw*backing,(int(small)*16+vk//16)*ch*backing))

# Every character shares a shell. Store one outline and one surface per style
# in the last row rather than decoding thousands of identical color masks.
for style in range(4):
    for part,inset in enumerate((0,1.3)):
        mask=Image.new("L",(cw*factor,ch*factor))
        draw=ImageDraw.Draw(mask)
        side,cap=(12,3) if style==3 else (2,1)
        left,top,right,bottom=side+inset,cap+inset,cw-side-inset,ch-cap-inset
        if style==2:
            cut=4.5
            points=[(left+cut,top),(right,top),(right,bottom-cut),
                    (right-cut,bottom),(left,bottom),(left,top+cut)]
            draw.polygon([coords(p) for p in points],fill=255)
        else:
            draw.rounded_rectangle(coords((left,top,right,bottom)),
                radius=(5 if style in (0,3) else 10)*factor,fill=255)
        cell=mask.resize((cw*backing,ch*backing),Image.Resampling.LANCZOS)
        masks.paste(cell,((2*style+part)*cw*backing,32*ch*backing))
masks.save(root/"data/scheme-key-masks.png",optimize=True)
