"""The photographs the styles are trained on: the first PD12M metadata shard (docs/requirements/styles-provenance.md).
   usage: get_content.py   (needs pd12m.000.parquet beside it; writes content/ and content_list.json)"""
import os, pyarrow.parquet as pq, random, re, io, requests, json, sys
from concurrent.futures import ThreadPoolExecutor
from PIL import Image
t=pq.read_table("pd12m.000.parquet").to_pylist()
bad=re.compile(r"drawing|painting|manuscript|illustrat|map\b|book|engrav|print\b|poster|text|page|sketch|diagram|coin|stamp|postcard|document|letter|newspaper|cartoon|sculpture|statue|portrait of|black and white|sepia|vintage|old photo|historical|lace|pattern|graph|chart|logo|screenshot|collage|painted|artwork",re.I)
good=re.compile(r"landscape|mountain|river|lake|sea\b|beach|city|street|building|church|house|village|garden|forest|trees|field|sky|sunset|bridge|boat|harbor|park|road|flowers|animal|bird|dog|cat|horse|people|man|woman|child|group|car\b|train|cafe|market|castle|tower|snow|farm|waterfall|valley",re.I)
random.seed(559)
c=[r for r in t if r["source"] in("Wikimedia Commons","iNaturalist") and r["mime_type"]=="image/jpeg" and r["width"]>=600 and r["height"]>=600 and r["license"] and not bad.search(r["caption"]) and good.search(r["caption"])]
print(len(c))
random.shuffle(c)
sel=c[:4600]
def get(r):
    if os.path.exists(f"content/{r['id']}.jpg"): return r
    try:
        b=requests.get(r["url"],timeout=40).content
        im=Image.open(io.BytesIO(b)); im.draft("RGB",(800,800)); im=im.convert("RGB")
        w,h=im.size; s=384/min(w,h)
        im=im.resize((max(384,round(w*s)),max(384,round(h*s))),Image.LANCZOS)
        im.save(f"content/{r['id']}.jpg",quality=93)
        return r
    except Exception as e: return None
with ThreadPoolExecutor(32) as ex: out=[r for r in ex.map(get,sel) if r]
json.dump([{k:r[k] for k in("id","url","hash","license","source")} for r in out],open("content_list.json","w"))
print(len(out))
