# Painting styles (Styles (AI)): provenance and training

Status: built 2026-11-09 (issue #559, requirement OM-23 in `on-device-models.md`; license reasoning ML-7 and ML-9 in `model-licenses.md`).

## The paintings

Each is flagged public domain by its museum's own interface (`is_public_domain: true` in the Art Institute of Chicago's API, `isPublicDomain: true` in the Metropolitan Museum's open-access API), read on 2026-11-09. The museums' data is CC0 (ML-9). Each painter died more than 70 years before 2026 and each work was made before 1931, so it is also public domain by age in the United States and the European Union. Only the painting's own image is used (no frame, label or mount that is not part of it).

| Style | Painter | Work | Year | Museum | Object | Why public domain |
|---|---|---|---|---|---|---|
| Van Gogh | Vincent van Gogh (Dutch, 1853-1890) | Fishing in Spring, the Pont de Clichy (Asnieres) | 1887 | Art Institute of Chicago | [109314](https://www.artic.edu/artworks/109314) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Munch | Edvard Munch (Norwegian, 1863-1944) | The Girl by the Window | 1893 | Art Institute of Chicago | [154235](https://www.artic.edu/artworks/154235) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Kandinsky | Vasily Kandinsky (Russian, 1866-1944) | Painting with Green Center | 1913 | Art Institute of Chicago | [8987](https://www.artic.edu/artworks/8987) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Gauguin | Paul Gauguin (French, 1848-1903) | Mahana no atua (Day of the God) | 1894 | Art Institute of Chicago | [27943](https://www.artic.edu/artworks/27943) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Cezanne | Paul Cezanne (French, 1839-1906) | The Bay of Marseille, Seen from L'Estaque | c. 1885 | Art Institute of Chicago | [16487](https://www.artic.edu/artworks/16487) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Turner | J. M. W. Turner (English, 1775-1851) | Fishing Boats with Hucksters Bargaining for Fish | 1837-38 | Art Institute of Chicago | [4796](https://www.artic.edu/artworks/4796) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Toulouse-Lautrec | Henri de Toulouse-Lautrec (French, 1864-1901) | At the Moulin Rouge | 1892-95 | Art Institute of Chicago | [61128](https://www.artic.edu/artworks/61128) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Hokusai | Katsushika Hokusai (Japanese, 1760-1849) | Under the Wave off Kanagawa (The Great Wave), a woodblock print | 1830-33 | Art Institute of Chicago | [24645](https://www.artic.edu/artworks/24645) | museum flags it public domain (`is_public_domain`); painter died in 1944 or earlier, work made before 1931 |
| Ink landscape | Wang Hui (Chinese, 1632-1717) | Landscape (hanging scroll, ink on paper) | dated 1693 | The Metropolitan Museum of Art | [36071](https://www.metmuseum.org/art/collection/search/36071) | museum flags it public domain (`isPublicDomain`); painter died in 1944 or earlier, work made before 1931 |

Tried and dropped (they did not look good enough, see Results): Seurat, A Sunday on La Grande Jatte (the dots are too small at this scale; the network gave blotchy mauve noise at two sizes of the painting and two weights); Rembrandt, Old Man with a Gold Chain (the painting is almost black; the network only darkens and smudges the picture, with the whole painting and with a crop of the face); Monet, Water Lilies and Stacks of Wheat (a pale violet or pastel wash with faint noise instead of brushwork, at three weights); Van Gogh, Wheat Field with Cypresses (Metropolitan Museum 436535, public domain): the network turned dark regions into flat black blocks; Van Gogh, Self-Portrait (Art Institute 80607): dark, noisy hatching.

## The photographs

PD12M (Spawning, `https://huggingface.co/datasets/Spawning/PD12M`, revision `867988b01138799b89d3ffdd5b4f7e1455951f32`, license CDLA-Permissive-2.0; its images are public domain or CC0, each row's `license` is the CC0 or public-domain-mark URL). Used: the first metadata shard, `metadata/pd12m.000.parquet` (100,000 rows, SHA-256 `89c6286341067eb76a780abf79a0b9b303a8ab1bf6b88c6a9a7be6b9b449e48b`), rows from Wikimedia Commons and iNaturalist only, JPEG, at least 600 by 600 pixels, with a caption that names scenery, buildings, people, animals or plants and none of drawing, painting, print, manuscript, map, book, sketch, sculpture, black and white, vintage and the like (`scripts/styles/get_content.py`), shuffled with seed 559; the first 4,600 were fetched and 4,478 downloaded, each scaled so its shorter side is 384 pixels. 3,005 are from Wikimedia Commons and 1,473 from iNaturalist; 4,111 carry the CC0 URL and 367 the public-domain mark. The ids are in `styles-content-ids.txt`.

## The training

`scripts/styles/style_train.py`, written from the paper (Johnson, Alahi, Fei-Fei, 2016) and the BSD-3-Clause pytorch/examples recipe: a transformer network of 1.68 million weights (9x9 convolution, two strided 3x3 convolutions, five residual blocks, two nearest-neighbor upsamplings with 3x3 convolutions, 9x9 convolution; instance normalization, reflection padding); the loss is the content distance at VGG16 relu2_2 plus a weight times the distance of the Gram matrices at relu1_2, relu2_2, relu3_3 and relu4_3 (Gram matrices divided by channels times pixels, mean squared error) plus a small total-variation term. VGG16 is torchvision's ImageNet weights (BSD-3-Clause), used only in the loss. Adam, learning rate 0.002 falling to 5 % on a cosine curve, batches of 8 random crops of 256 by 256 (scale 0.35 to 1 of the photograph, mirrored), 4,000 steps (about 7 passes over the photographs), seed 559, one NVIDIA RTX 4090 shared with other work (about 7.5 steps a second, 9 minutes a style, 3 GB of graphics memory). The weight of the style term was tuned for each painting by looking at the sample photographs (the table). The file is the network exported to ONNX (opset 17, input `image` 0 to 1 RGB, output `painted`, any height and width, one file of 6,760,225 bytes), and its answers agree with PyTorch's to within 2e-5 on four sizes (`scripts/styles/export.py`).

| Style | Style-term weight | Painting read at (long side, px) | File SHA-256 |
|---|---|---|---|
| Van Gogh | 5e5 | 640 | `8ce7c591a2023d326676a0fc3cfc1b61d0704877aa50d2eedcb5318d96747b9a` |
| Munch | 4e5 | 600 | `5679e67973dd3c6568843affcc6238a35998e9f0f99fd8059630b05a4a3dcd82` |
| Kandinsky | 3e5 | 512 | `fc007c41f38d82cbaf765a5a648d0b6d4e17281a42ab9d69fdc967a01f9fce45` |
| Gauguin | 3e5 | 512 | `ffea8108f02e4b3e483ae21683203399ae8e4008a3666b8f55c729f4ae2db5bc` |
| Cezanne | 8e5 | 512 | `ab8b7d1ba44a1ad3ac26f15be2ede7c4f42cfd8364cd9e43507cdea966ae951c` |
| Turner | 8e5 | 512 | `432623398529959623f0820f03663dcbe368bf4076d7821734cb770f80c11aec` |
| Toulouse-Lautrec | 5e5 | 600 | `2f101bee201b381f6dd65831b3e6af6dd0f8821a81a3253724868a8c437ace73` |
| Hokusai | 3e5 | 512 | `169d848d3038f82b2d8d4a138a57607a9d4c8bbf9fb50100e97e3a4a3fc0aded` |
| Ink landscape | 5e5 | 600 | `fe73fe3baadce7fd7255cb7d30678c2d2eb5092f8bb8eae19a695bf2fa0ec77e` |

## Results

- **Van Gogh**: good. Short, bright dabs and a swirling sky in blue-green and yellow; photographs keep their content, skin turns a little blue-green and the picture is muted. The painting's red border was cropped away (6 % on each side) after the first run painted it around the photographs.
- **Munch**: good. A wavy blue-and-red crayon texture over the picture, strongest in skies and dark areas; the content stays clear.
- **Kandinsky**: very good. Large flat color patches and dark strokes, strongly abstract and still readable; the strongest look of the set.
- **Gauguin**: good. Flat pink, blue and green patches in the sky and the dark areas, saturated; faces take some blue patches, which suits the painting.
- **Cezanne**: fair to good. Chalky blue and orange, with faint faceted strokes; pleasant on landscapes and buildings, skin turns blue.
- **Turner**: fair. A warm hazy golden light and soft strokes; the subtlest style, at its best on landscapes and night scenes, little change on faces.
- **Toulouse-Lautrec**: fair. Brown, orange and teal, painted on dark cardboard: it makes every picture dark and gloomy, but it is clearly its own look.
- **Hokusai**: very good. Indigo and cream of a woodblock print with wave-pattern texture; portraits and buildings read as prints.
- **Ink landscape**: very good. A sepia ink-and-brush drawing, with the strokes of the scroll's rocks and trees in the shading; shapes and faces stay crisp. The scroll's mounting and inscription were cropped away first, as the first run copied its black corners.

## Speed

CPU (the app, release build, on a computer with other work running): a picture of any size from 1 to 6 megapixels is painted in 1.1 to 2.2 seconds, because the network reads at most 768 pixels on its longest side (0.44 megapixel) and the painting is enlarged; the network alone takes about 0.55 second on the processor for that size (ONNX Runtime) and 2.9 seconds at 2 megapixels, the size it would take without the reduction. Graphics card (PyTorch on the shared RTX 4090): 7 ms at 0.44 megapixel and 38 ms at 2 megapixels. The app runs on the processor unless the graphics card is chosen (OM-19), so 2 seconds is what a person sees; the browser build does not offer the effect (it needs the desktop app, UX-188).

