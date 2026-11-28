"""Draw the controller at the same design coordinates as controller_map.rs."""
from pathlib import Path
from math import cos, sin, tau
from PIL import Image, ImageDraw, ImageFont

root = Path(__file__).resolve().parents[1]
S = 3
im = Image.new("RGBA", (450*S, 242*S))
d = ImageDraw.Draw(im)
def coords(values): return tuple(round(v*S) for v in values)
def rr(box, r, fill, outline=None, width=1):
    d.rounded_rectangle(coords(box), r*S, fill, outline, round(width*S))
def ring(x,y,r,fill):
    d.ellipse(coords((x-r,y-r,x+r,y+r)), fill)
def text(x,y,v,size,color):
    font=ImageFont.truetype(str(root/"fonts/JosefinSans-Bold.ttf"),size*S)
    d.text(coords((x,y)),v,font=font,fill=color,anchor="mm")
def curve(start, segments):
    pts=[start]
    for a,b,c in segments:
        p=pts[-1]
        for i in range(1,25):
            t=i/24; u=1-t
            pts.append(tuple(u**3*p[j]+3*u*u*t*a[j]+3*u*t*t*b[j]+t**3*c[j] for j in (0,1)))
    return pts
def gradient(points,stops):
    mask=Image.new("L",im.size)
    ImageDraw.Draw(mask).polygon([coords(p) for p in points],fill=255)
    strip=Image.new("RGBA",(1,im.height))
    for y in range(im.height):
        t=y/(S*242)
        for (a,c),(b,e) in zip(stops,stops[1:]):
            if t<=b:
                w=max(0,(t-a)/(b-a))
                strip.putpixel((0,y),tuple(round(v+(z-v)*w) for v,z in zip(c,e))+(255,))
                break
    im.paste(strip.resize(im.size),mask=mask)
def line(points,color,width):
    d.line([coords(p) for p in points], fill=color, width=round(width*S),joint="curve")

for x in (104,346):
    rr((x-25,7,x+25,44),11,"#14141d","#555160",1)
    rr((x-32,22,x+32,57),14,"#e4e0ea","#302e3a",2)
    text(x,18,"LT" if x==104 else "RT",10,"#f8f3fc")
half=curve((225,42),[
    ((194,42),(158,40),(143,39)),((136,39),(135,30),(124,30)),
    ((84,27),(65,39),(52,71)),((34,107),(13,179),(14,198)),
    ((12,218),(19,225),(43,234)),((52,238),(72,214),(86,201)),
    ((105,182),(112,185),(137,186)),((167,188),(199,186),(225,186))])
outline=half+[(450-x,y) for x,y in reversed(half)]
gradient(outline,[(0,(255,254,255)),(.38,(247,246,249)),(.65,(229,226,234)),(.86,(208,206,217)),(1,(143,139,157))])
line(outline+[outline[0]],"#17151f",3)
for side in (1,-1):
    mirror=lambda p: (p[0] if side==1 else 450-p[0],p[1])
    edge=curve((39,225),[((60,197),(65,163),(78,140)),((58,175),(52,197),(39,225))])
    d.polygon([coords(mirror(p)) for p in edge],fill="#dcdae3")
    shoulder=curve((57,72),[((67,48),(90,39),(120,38)),((134,37),(142,42),(157,44))])
    line([mirror(p) for p in shoulder],"#d8cbe8",3)
for x,label in [(97,"LB"),(355,"RB")]: text(x,48,label,10,"#625b71")
for x,y in [(101,97),(291,156)]:
    for radius,color,offset in [(32,"#dcd9e1",1),(29,"#a6a2aa",1),(27,"#282830",0),(24,"#121318",0),(21,"#46434d",-1),(18,"#27262e",-1),(15,"#333139",-1)]:
        ring(x,y+offset,radius,color)
    for i in range(44):
        a=tau*i/44;ring(x+22*cos(a),y+22*sin(a),.55,"#76717a")
ring(164,156,32,"#aaa6b0");ring(164,156,29,"#222129")
rr((154,129,174,183),3,"#45424a");rr((137,146,191,166),3,"#45424a")
line([(155,130),(173,130)],"#75717a",1);line([(138,147),(153,147)],"#75717a",1)
for x,y,v in [(358,109,"A"),(380,87,"B"),(336,87,"X"),(358,65,"Y")]:
    ring(x,y+1,12,"#b5b0bb");ring(x,y,11,"#1d1c24");ring(x,y-1,9,"#34323c")
    text(x,y,v,15,"#fffdfb")
for x in (195,257):
    ring(x,96,8,"#c2bec9");ring(x,95,7,"#faf9fc")
    if x==195:
        d.rectangle(coords((x-3,92,x+1,96)),outline="#676274",width=S)
        d.rectangle(coords((x-1,94,x+3,98)),outline="#676274",width=S)
    else:
        for y in (93,95,97):line([(x-3,y),(x+3,y)],"#676274",1)
# A small palm medallion above the two menu switches.
ring(225,64,12,"#393541");line([(223,72),(225,64),(226,60)],"#efdae9",1.5)
for tip in [(218,64),(220,58),(226,56),(232,60),(232,65)]:
    line(curve((225,61),[((225,58),((tip[0]+225)/2,tip[1]-2),tip)]),"#efdae9",1.3)
im.save(root/"data/controller-pearl.png",optimize=True)
