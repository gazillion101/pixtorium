{-# OPTIONS --safe #-}
-- Canon CR3 sensor data ("CRX"): from an ISO base media file of brand
-- `crx ` to the sensor's Bayer mosaic. Requirement: docs/requirements/formats.md F-6h.
--
-- This module states the format; it is meant to be enough for an engineer
-- who has not seen any other implementation to write a bit-exact decoder.
-- Everything is a function over lists, naturals, integers and bit-lists.
-- Where the text and a definition seem to disagree, the definition wins;
-- every `refl` below is checked by Agda.
--
-- The model was written from the format, and then checked by decoding
-- fifteen public sample files from eleven camera models (EOS R, R3, R5,
-- R5 Mark II, R6, R7, R8, R10, R50, R100 and PowerShot G7 X Mark III;
-- raw.pixls.us, CC0; lossless and lossy; with and without dual pixel; one
-- tile and two tile columns; no wavelet and 3 wavelet levels) with a
-- program written from this model, and comparing every sample of the
-- mosaic against an independent reader: all agree. What no sample
-- exercised is marked "UNVERIFIED" in the text. The line codes, the
-- quantization map, the geometry, the transform and two whole-sample
-- examples carry their own checked examples (the numbers in them come
-- from that program).
--
-- Sections are numbered by topic. The text is in the order Agda needs
-- (a name must be defined before it is used): 1, 10, 5, 6, 7, 4, 8, 2, 3, 9, 11.
--   1  Small arithmetic: shifts, zigzag, clamping.
--   2  The file: boxes, the track of the sensor data, the image header CMP1.
--   3  The sample: the header in front of the data, tiles, planes, subbands.
--   4  Tiles, subband sizes and the overlap between tiles.
--   5  Bits and symbols: the bit order, the adaptive Golomb code, runs.
--   6  One line of a subband: the two line codes; a whole subband.
--   7  Quantization: the step of a coefficient; the tile's quantization map.
--   8  The inverse wavelet.
--   9  From planes to the mosaic: colors, layout, offset, crop, levels.
--  10  Constants.
--  11  What is refused, what is not covered.
module Crx where

open import Data.Bool.Base using (Bool; true; false; not; _∧_; _∨_; if_then_else_)
open import Data.Nat.Base using (ℕ; zero; suc; _+_; _*_; _∸_; _≤ᵇ_; _<ᵇ_; _≡ᵇ_)
open import Data.Integer.Base as ℤ using (ℤ; +_; -[1+_]; ∣_∣)
open import Data.List.Base using (List; []; _∷_; _++_; length; map; replicate; take; drop; reverse; zipWith)
open import Data.Maybe.Base using (Maybe; just; nothing; _>>=_; maybe)
open import Data.Product.Base using (_×_; _,_; proj₁; proj₂)
open import Agda.Builtin.Nat using (div-helper; mod-helper)
open import Data.Char.Base using (Char)
open import Data.String.Base using (String; toList)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

infixl 6 _+ᶻ_ _-ᶻ_
infixl 7 _*ᶻ_

------------------------------------------------------------------------
-- 1  Small arithmetic.
--
-- All sample values, coefficients and predictions are signed integers that
-- fit in 32 bits; no step of a valid file overflows, so ℤ is used without
-- wrap-around. `>>` on a negative number is the arithmetic (flooring) shift.

_+ᶻ_ _-ᶻ_ _*ᶻ_ : ℤ → ℤ → ℤ
_+ᶻ_ = ℤ._+_
_-ᶻ_ = ℤ._-_
_*ᶻ_ = ℤ._*_

fromℕ : ℕ → ℤ
fromℕ n = + n

absᶻ : ℤ → ℕ
absᶻ = ∣_∣

isNeg : ℤ → Bool
isNeg (+ _)      = false
isNeg -[1+ _ ]   = true

isZero : ℤ → Bool
isZero (+ zero)    = true
isZero (+ suc _)   = false
isZero -[1+ _ ]    = false

-- a < b, a ≤ b on ℤ
_<ᶻ_ : ℤ → ℤ → Bool
a <ᶻ b = not (b ℤ.≤ᵇ a)

_≡ᶻ_ : ℤ → ℤ → Bool
a ≡ᶻ b = (a ℤ.≤ᵇ b) ∧ (b ℤ.≤ᵇ a)

-- n div d and n mod d for d > 0 (d = 0 is never used). These two use the
-- language's fast built-in division; the rest of the module is plain recursion.
divℕ : ℕ → ℕ → ℕ
divℕ n zero    = zero
divℕ n (suc m) = div-helper 0 m n m

modℕ : ℕ → ℕ → ℕ
modℕ n zero    = n
modℕ n (suc m) = mod-helper 0 m n m

-- n >> 1, n & 1 and n >> k on naturals (division by 2 and 2^k, rounding down)
half : ℕ → ℕ
half n = divℕ n 2

odd : ℕ → Bool
odd n = modℕ n 2 ≡ᵇ 1

pow2 : ℕ → ℕ
pow2 zero    = 1
pow2 (suc k) = 2 * pow2 k

shrℕ : ℕ → ℕ → ℕ
shrℕ n k = divℕ n (pow2 k)

-- x >> k on integers: the floor of x / 2^k.
asr : ℤ → ℕ → ℤ
asr (+ n)    k = + (shrℕ n k)
asr -[1+ n ] k = -[1+ shrℕ n k ]

-- x << k
shl : ℤ → ℕ → ℤ
shl x k = x *ᶻ (+ pow2 k)

minℕ : ℕ → ℕ → ℕ
minℕ a b = if a ≤ᵇ b then a else b

maxℕ : ℕ → ℕ → ℕ
maxℕ a b = if a ≤ᵇ b then b else a

-- clamp x into [lo, hi]
clampᶻ : ℤ → ℤ → ℤ → ℤ
clampᶻ lo hi x = if x <ᶻ lo then lo else (if hi <ᶻ x then hi else x)

-- The unsigned code ↔ signed value map ("zigzag") used by every symbol:
--   0 ↦ 0, 1 ↦ -1, 2 ↦ 1, 3 ↦ -2, 4 ↦ 2, …
-- that is  c ↦ (c & 1 ? -(c >> 1) - 1 : c >> 1).
zigzag : ℕ → ℤ
zigzag c = if odd c then -[1+ half c ] else + half c

-- The same after adding one to the code, for a value known to be nonzero.
zigzag₁ : ℕ → ℤ
zigzag₁ c = zigzag (suc c)

zigzag-examples :
  (zigzag 0 ≡ + 0) × (zigzag 1 ≡ -[1+ 0 ]) × (zigzag 2 ≡ + 1) × (zigzag 3 ≡ -[1+ 1 ]) × (zigzag 4 ≡ + 2)
  × (zigzag₁ 0 ≡ -[1+ 0 ]) × (asr -[1+ 4 ] 1 ≡ -[1+ 2 ]) × (asr (+ 5) 1 ≡ + 2)
zigzag-examples = refl , refl , refl , refl , refl , refl , refl , refl

-- Lookup in a list of naturals; a missing entry reads as 0.
indexℕ : List ℕ → ℕ → ℕ
indexℕ []       _       = 0
indexℕ (x ∷ _)  zero    = x
indexℕ (_ ∷ xs) (suc i) = indexℕ xs i

-- Lookup in a list of integers; a missing entry reads as 0.
indexᶻ : List ℤ → ℕ → ℤ
indexᶻ []       _       = + 0
indexᶻ (x ∷ _)  zero    = x
indexᶻ (_ ∷ xs) (suc i) = indexᶻ xs i

-- Lookup that repeats the last entry for an index past the end (mirror
-- at the far edge); 0 for an empty list.
indexClamp : List ℤ → ℕ → ℤ
indexClamp []           _       = + 0
indexClamp (x ∷ [])     _       = x
indexClamp (x ∷ _ ∷ _)  zero    = x
indexClamp (_ ∷ y ∷ xs) (suc i) = indexClamp (y ∷ xs) i

headᶻ : List ℤ → ℤ
headᶻ []      = + 0
headᶻ (x ∷ _) = x

-- n copies of v pushed on a list
pushCopies : ℕ → ℤ → List ℤ → List ℤ
pushCopies zero    v acc = acc
pushCopies (suc n) v acc = pushCopies n v (v ∷ acc)

------------------------------------------------------------------------
-- 5  Bits and symbols (stated early because everything uses them).
--
-- Bit order. A subband's data is a sequence of bytes. Its bits are taken
-- from the first byte to the last, and inside a byte from the most
-- significant bit to the least significant one. `Bits` below is that
-- sequence, one Bool per bit (true = 1). Reading past the end is an error
-- (`nothing`): the whole file is then refused.

Bits : Set
Bits = List Bool

byteBits : ℕ → Bits   -- one byte, most significant bit first
byteBits b = go 8 b []
  where
    go : ℕ → ℕ → Bits → Bits
    go zero    _ acc = acc
    go (suc k) n acc = go k (half n) (odd n ∷ acc)

bitsOfBytes : List ℕ → Bits
bitsOfBytes []       = []
bitsOfBytes (b ∷ bs) = byteBits b ++ bitsOfBytes bs

-- For the examples: "0110" is the bits 0,1,1,0.
bitsOfString : String → Bits
bitsOfString s = map (λ c → c ≡ᶜ '1') (toList s)
  where
    open import Data.Char.Base using (_≈ᵇ_)
    _≡ᶜ_ : Char → Char → Bool
    _≡ᶜ_ = _≈ᵇ_

-- Take n bits as an unsigned number (first bit = most significant).
getBits : ℕ → Bits → Maybe (ℕ × Bits)
getBits n bs = go n 0 bs
  where
    go : ℕ → ℕ → Bits → Maybe (ℕ × Bits)
    go zero    acc r        = just (acc , r)
    go (suc k) acc []       = nothing
    go (suc k) acc (b ∷ r)  = go k (acc + acc + (if b then 1 else 0)) r

-- Count the zero bits before the next one bit, and consume that one bit too.
getZeros : Bits → Maybe (ℕ × Bits)
getZeros bs = go 0 bs
  where
    go : ℕ → Bits → Maybe (ℕ × Bits)
    go acc []            = nothing
    go acc (true ∷ r)    = just (acc , r)
    go acc (false ∷ r)   = go (suc acc) r

bits-examples :
  (getBits 3 (bitsOfString "101100") ≡ just (5 , bitsOfString "100"))
  × (getZeros (bitsOfString "0001101") ≡ just (3 , bitsOfString "101"))
  × (getZeros (bitsOfString "000") ≡ nothing)
bits-examples = refl , refl , refl

------------------------------------------------------------------------
-- 10  Constants (placed early because Agda wants names before their use).
--
-- Each table is a fact of the format; what it is and how it is used is
-- said next to it.

-- Run-length stages. A run of repeated values is coded with a stage
-- number s in 0..31 that adapts as runs are read (see `readRun`).
-- `runBlock s` is how much a continuation bit adds to the run at stage s;
-- `runTailBits s` is how many literal bits close the run at stage s.
runBlock : List ℕ
runBlock = 1 ∷ 1 ∷ 1 ∷ 1 ∷ 2 ∷ 2 ∷ 2 ∷ 2 ∷ 4 ∷ 4 ∷ 4 ∷ 4 ∷ 8 ∷ 8 ∷ 8 ∷ 8 ∷ 16 ∷ 16 ∷ 32 ∷ 32 ∷ 64 ∷ 64 ∷ 128 ∷ 128
         ∷ 256 ∷ 512 ∷ 1024 ∷ 2048 ∷ 4096 ∷ 8192 ∷ 16384 ∷ 32768 ∷ []

runTailBits : List ℕ
runTailBits = 0 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷ 2 ∷ 2 ∷ 2 ∷ 2 ∷ 3 ∷ 3 ∷ 3 ∷ 3 ∷ 4 ∷ 4 ∷ 5 ∷ 5 ∷ 6 ∷ 6 ∷ 7 ∷ 7
             ∷ 8 ∷ 9 ∷ 10 ∷ 11 ∷ 12 ∷ 13 ∷ 14 ∷ 15 ∷ []

-- Quantization step bases: the six values 40, 45, 51, 57, 64, 72 (roughly
-- 2^(1/6) apart, times 2^(5+1/2) in total). A quantization index q
-- stands for the step  stepBase (q mod 6) · 2^(q div 6) / 64  (see §7).
stepBase : List ℕ
stepBase = 40 ∷ 45 ∷ 51 ∷ 57 ∷ 64 ∷ 72 ∷ []

-- Overlap between neighbouring tiles (see §4). A table of 3 × 8 × 6
-- entries, flattened: entry  48·(L-1) + 6·r + j,  where L is the number of
-- wavelet levels (1..3), r is the tile's width (or height) mod 8 and j in
-- 0..5 selects one of the two counts for each of up to three levels:
-- j = 2·d and j = 2·d+1 for the level d counted from the finest (d = 0).
-- The first of the pair is the number of extra coefficients that the
-- "high" bands carry past the tile edge, the second the number that the
-- "low" bands carry; they are only used on a side where the tile has a
-- neighbour (right for widths, bottom for heights).
overlapTable : List ℕ
overlapTable =
  -- one level
  1 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷
  1 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷
  -- two levels
  1 ∷ 1 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 2 ∷ 2 ∷ 1 ∷ 0 ∷ 0 ∷   1 ∷ 1 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷
  1 ∷ 1 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷   1 ∷ 0 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷   1 ∷ 2 ∷ 2 ∷ 1 ∷ 0 ∷ 0 ∷   1 ∷ 1 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷
  -- three levels
  1 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷   1 ∷ 0 ∷ 1 ∷ 0 ∷ 1 ∷ 0 ∷   1 ∷ 2 ∷ 2 ∷ 2 ∷ 2 ∷ 1 ∷   1 ∷ 1 ∷ 1 ∷ 2 ∷ 2 ∷ 1 ∷
  1 ∷ 1 ∷ 1 ∷ 2 ∷ 2 ∷ 1 ∷   1 ∷ 0 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷   1 ∷ 2 ∷ 2 ∷ 1 ∷ 1 ∷ 1 ∷   1 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷ 1 ∷ []

-- The tail of the tile table for L levels, residue r.
overlapAt : ℕ → ℕ → ℕ → ℕ
overlapAt levels r j = indexℕ overlapTable ((48 * (levels ∸ 1)) + (6 * r) + j)

mod8 : ℕ → ℕ
mod8 n = modℕ n 8

-- ceil(n / 2)
ceilHalf : ℕ → ℕ
ceilHalf n = half (suc n)

overlap-examples : (overlapAt 3 0 0 ≡ 1) × (overlapAt 3 2 3 ≡ 2) × (overlapAt 2 1 3 ≡ 0) × (mod8 1088 ≡ 0) × (mod8 1425 ≡ 1)
overlap-examples = refl , refl , refl , refl , refl

------------------------------------------------------------------------
-- 5  Bits and symbols (continued): the adaptive Golomb code.
--
-- A coefficient is not stored as a plain number. The decoder keeps, for
-- each subband, a state with
--   · the unread bits,
--   · k, the Golomb parameter, 0..15 (starts at 0 on the first line),
--   · s, the stage of the run-length code, 0..31 (starts at 0).
-- Both k and s carry over from one line to the next.

xorB : Bool → Bool → Bool
xorB true  b = not b
xorB false b = b

-- A code word: count the zero bits z before a one bit (the one is
-- consumed). If z ≥ esc the word is the next escBits bits, read as an
-- unsigned number (an escape: a long run of zeros announces a large
-- value). Otherwise the word is  z·2^k + (the next k bits).
escapeCode : ℕ → ℕ → ℕ → Bits → Maybe (ℕ × Bits)
escapeCode esc escBits k bs =
  getZeros bs >>= λ { (z , r) →
    if esc ≤ᵇ z then getBits escBits r
    else (if k ≡ᵇ 0 then just (z , r)
          else getBits k r >>= λ { (v , r′) → just (z * pow2 k + v , r′) }) }

-- The next Golomb parameter after a code word c was read with parameter k:
-- one less when c is below half of 2^k (small), one more when c lies more
-- than two (or five) units of 2^k above, then limited to `cap` (when cap
-- is not 0).
kNext : ℕ → ℕ → ℕ → ℕ
kNext k c cap = capIt ((k ∸ dec) + inc₁ + inc₂)
  where
    q    = shrℕ c k
    dec  = if c <ᵇ half (pow2 k) then 1 else 0
    inc₁ = if 2 <ᵇ q then 1 else 0
    inc₂ = if 5 <ᵇ q then 1 else 0
    capIt : ℕ → ℕ
    capIt n = if cap ≡ᵇ 0 then n else minℕ n cap

record Coder : Set where
  constructor coder
  field
    stream : Bits   -- unread bits
    kPar   : ℕ      -- Golomb parameter
    runPar : ℕ      -- run stage
open Coder

setK : Coder → ℕ → Coder
setK c k = coder (stream c) k (runPar c)

-- A code word for a coefficient: escape at 41 zeros, then 21 bits.
-- (The caller updates k with `kNext`, because the rule differs by line code.)
readCoef : Coder → Maybe (ℕ × Coder)
readCoef c = escapeCode 41 21 (kPar c) (stream c) >>= λ { (v , r) → just (v , coder r (kPar c) (runPar c)) }

-- A run of repeated values. `len` is the number of positions still to
-- fill on the line (at least 2). Reading:
--   · a 0 bit: the run is 0 long;
--   · a 1 bit: the run is at least 1; then, as long as the next bit is 1,
--     add `runBlock s` and advance the stage s (up to 31); if the run
--     would exceed len it is cut to len and reading stops, as it does
--     when it reaches len exactly;
--   · after a 0 bit (and only if the run is still short of len) read
--     `runTailBits s` literal bits and add them, then lower s by one (down to 0).
-- A run longer than len is an error.
readRun : ℕ → Coder → Maybe (ℕ × Coder)
readRun len c with stream c
... | []            = nothing
... | false ∷ r     = just (0 , coder r (kPar c) (runPar c))
... | true  ∷ r     = grow 1 (runPar c) r
  where
    bump : ℕ → ℕ
    bump s = if s <ᵇ 31 then suc s else s
    lower : ℕ → ℕ
    lower zero    = zero
    lower (suc s) = s
    grow : ℕ → ℕ → Bits → Maybe (ℕ × Coder)
    grow n s []            = nothing
    grow n s (true ∷ r)    =
      let n′ = n + indexℕ runBlock s in
      if len <ᵇ n′ then just (len , coder r (kPar c) s)
      else (if n′ ≡ᵇ len then just (n′ , coder r (kPar c) (bump s))
            else grow n′ (bump s) r)
    grow n s (false ∷ r)   =
      getBits (indexℕ runTailBits s) r >>= λ { (t , r′) →
        let n′ = n + t in
        if len <ᵇ n′ then nothing else just (n′ , coder r′ (kPar c) (lower s)) }

-- Worked examples. Run with len 10, stage 0: bits 1 1 1 0 ...
--   1        run ≥ 1
--   1        add runBlock 0 = 1 → 2, stage 1
--   1        add runBlock 1 = 1 → 3, stage 2
--   0        stop; stage 2 has no tail bits; stage becomes 1
-- so the run is 3.
runs-examples :
  (readRun 10 (coder (bitsOfString "1110") 0 0) ≡ just (3 , coder [] 0 1))
  × (readRun 10 (coder (bitsOfString "0") 0 5) ≡ just (0 , coder [] 0 5))
  -- stage 4 has one tail bit: "10" then tail "1": run 1 + 1 = 2, stage 3
  × (readRun 10 (coder (bitsOfString "101") 0 4) ≡ just (2 , coder [] 0 3))
runs-examples = refl , refl , refl

kNext-examples :
  (kNext 0 0 15 ≡ 0) × (kNext 0 2 15 ≡ 0) × (kNext 0 3 15 ≡ 1) × (kNext 0 6 15 ≡ 2) × (kNext 0 20 15 ≡ 2) × (kNext 3 1 15 ≡ 2)
  × (kNext 14 100000 15 ≡ 15) × (kNext 5 9 0 ≡ 4)
kNext-examples = refl , refl , refl , refl , refl , refl , refl , refl

escape-examples :
  -- k = 2, zeros = 1, then bits "10": (1 << 2) | 2 = 6
  (escapeCode 41 21 2 (bitsOfString "01" ++ bitsOfString "10") ≡ just (6 , []))
  -- k = 0: the code is the zero count
  × (escapeCode 41 21 0 (bitsOfString "0001") ≡ just (3 , []))
escape-examples = refl , refl

------------------------------------------------------------------------
-- 6  One line of a subband.
--
-- A subband is a W × H array of signed integers decoded line by line,
-- top to bottom, from its own bit stream; the subbands of a tile never
-- read each other's bits, so they can be decoded in any order or in
-- parallel. Two line codes exist.
--
--   · "predicted": every value is the sum of a prediction from its
--     neighbours (left, above, above-left, above-right) and a decoded
--     error. Used for subband 0 of a tile-plane whose component header
--     has the flag (§3; set in every sample file seen).
--   · "plain": the values themselves are decoded (no prediction), but the
--     Golomb parameter is steered by the parameters used on the line above.
--     Used for all other subbands (and for subband 0 without the flag).
--
-- A line is held as a list. The "extended" form of a line of W values is
--   pad ∷ v₀ ∷ … ∷ v_{W-1} ∷ end ∷ []
-- where `pad` and `end` are neighbours that do not exist: they are given
-- below for each code, and the next line reads its above-left, above and
-- above-right neighbours of position x from places x, x+1, x+2 of the
-- extended line above.

-- The median-edge predictor. Inputs: the left value, the value above, the
-- horizontal slope dH = above − above-left and the vertical slope
-- dV = above-left − left. Let a = (dV < 0) xor (dH < 0) and
-- b = (left < above) xor (dH < 0). Then
--   a = 0        →  left + dH
--   a = 1, b = 0 →  left
--   a = 1, b = 1 →  above
predict : ℤ → ℤ → ℤ → ℤ → ℤ
predict left above dH dV =
  if xorB (isNeg dV) (isNeg dH)
  then (if xorB (left <ᶻ above) (isNeg dH) then above else left)
  else left +ᶻ dH

-- The end of a predicted line: the reversed accumulator `acc` (last value
-- first, then the values, finally the pad) becomes the extended line.
extendPredicted : List ℤ → List ℤ
extendPredicted acc = reverse acc ++ ((headᶻ acc +ᶻ + 1) ∷ [])

-- The error half of the update: new k after a value whose code was `code`
-- and whose right-hand neighbour above makes the step `d` (the "next
-- delta"): the rule steers k with the mean of the code and twice the
-- gradient above.
steer : ℕ → ℤ → ℕ
steer code d = half (code + 2 * absᶻ d)

----------------------------------------------------------------------
-- 6.1  Predicted line, first line of the subband.
--
-- There is no line above: the left neighbour of the first value is 0
-- (pad = 0) and every value is predicted by its left neighbour only.
-- Reading position by position with `len` positions left (at the start
-- len = W), while len ≥ 2:
--   · left ≠ 0: read a code c; value = left + zigzag c.
--   · left = 0: read a run n (§5) and fill n zeros; if nothing is left
--     the line is done. Otherwise read a code c; value = zigzag c
--     (the prediction is 0).
--   After a code: k ← kNext k c 15.
-- With len = 1 left: read a code; value = left + zigzag c; k ← kNext k c 15.
-- The extended line ends with  last value + 1.

predTopEnd : ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)
predTopEnd (suc zero) acc c =
  readCoef c >>= λ { (code , c₁) →
    just (((headᶻ acc +ᶻ zigzag code) ∷ acc) , setK c₁ (kNext (kPar c₁) code 15)) }
predTopEnd _ acc c = just (acc , c)

predTopStep : (ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)) → ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)
predTopStep rec len acc c =
  if not (isZero (headᶻ acc))
  then (readCoef c >>= λ { (code , c₁) →
          rec (len ∸ 1) ((headᶻ acc +ᶻ zigzag code) ∷ acc) (setK c₁ (kNext (kPar c₁) code 15)) })
  else (readRun len c >>= λ { (n , c₁) →
          let len₁ = len ∸ n
              acc₁ = pushCopies n (headᶻ acc) acc
          in if len₁ ≡ᵇ 0 then just (acc₁ , c₁)
             else (readCoef c₁ >>= λ { (code , c₂) →
                     rec (len₁ ∸ 1) (zigzag code ∷ acc₁) (setK c₂ (kNext (kPar c₂) code 15)) }) })

predTopGo : ℕ → ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)
predTopGo zero    len acc c = if len ≤ᵇ 1 then predTopEnd len acc c else nothing
predTopGo (suc f) len acc c = if len ≤ᵇ 1 then predTopEnd len acc c else predTopStep (predTopGo f) len acc c

-- The whole first line: (extended line, state after it).
predTopLine : ℕ → Coder → Maybe (List ℤ × Coder)
predTopLine w c = predTopGo w w (+ 0 ∷ []) c >>= λ { (acc , c′) → just (extendPredicted acc , c′) }

----------------------------------------------------------------------
-- 6.2  Predicted line, later lines.
--
-- `P` is the extended line above. The left neighbour of the first value
-- is the first value above (so the pad of this line is P's first value).
-- At position x (x = 0 for the first value) with len = W − x ≥ 2 left:
--   let left = the value just decoded (or the pad), p0, p1, p2 = P at
--   places x, x+1, x+2 (above-left, above, above-right).
--   · unless left = p1 = p2 (a flat area): read a code c;
--       value = predict left p1 (p1−p0) (p0−left) + zigzag c;
--       k ← kNext k (steer c (p2−p1)) 15.
--   · left = p1 = p2: read a run n and fill n copies of left; if
--     nothing is left the line is done; otherwise, with the position
--     advanced by n and p1, p2 re-read there: read a code c; the
--     value is p1 + zigzag c (predicted from above only);
--     k ← kNext k (steer c (p2−p1)) 15 if two or more positions were
--     left, else kNext k c 15.
-- With len = 1: read a code; value = predict … + zigzag c; k ← kNext k c 15.
-- The extended line ends with  last value + 1.

predNextEnd : List ℤ → ℕ → ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)
predNextEnd p (suc zero) x acc c =
  let left = headᶻ acc ; p0 = indexᶻ p x ; p1 = indexᶻ p (suc x)
  in readCoef c >>= λ { (code , c₁) →
       just ((predict left p1 (p1 -ᶻ p0) (p0 -ᶻ left) +ᶻ zigzag code) ∷ acc , setK c₁ (kNext (kPar c₁) code 15)) }
predNextEnd p _ x acc c = just (acc , c)

predNextStep : (ℕ → ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)) → List ℤ → ℕ → ℕ → List ℤ → Coder
             → Maybe (List ℤ × Coder)
predNextStep rec p len x acc c =
  let left = headᶻ acc ; p0 = indexᶻ p x ; p1 = indexᶻ p (suc x) ; p2 = indexᶻ p (suc (suc x))
  in if not ((left ≡ᶻ p1) ∧ (left ≡ᶻ p2))
     then (readCoef c >>= λ { (code , c₁) →
             rec (len ∸ 1) (suc x)
                 ((predict left p1 (p1 -ᶻ p0) (p0 -ᶻ left) +ᶻ zigzag code) ∷ acc)
                 (setK c₁ (kNext (kPar c₁) (steer code (p2 -ᶻ p1)) 15)) })
     else (readRun len c >>= λ { (n , c₁) →
             let len₁ = len ∸ n
                 x₁   = x + n
                 acc₁ = pushCopies n left acc
                 q₁   = indexᶻ p (suc x₁)
                 q₂   = indexᶻ p (suc (suc x₁))
             in if len₁ ≡ᵇ 0 then just (acc₁ , c₁)
                else (readCoef c₁ >>= λ { (code , c₂) →
                        rec (len₁ ∸ 1) (suc x₁) ((q₁ +ᶻ zigzag code) ∷ acc₁)
                            (setK c₂ (if 1 <ᵇ len₁ then kNext (kPar c₂) (steer code (q₂ -ᶻ q₁)) 15
                                      else kNext (kPar c₂) code 15)) }) })

predNextGo : List ℤ → ℕ → ℕ → ℕ → List ℤ → Coder → Maybe (List ℤ × Coder)
predNextGo p zero    len x acc c = if len ≤ᵇ 1 then predNextEnd p len x acc c else nothing
predNextGo p (suc f) len x acc c =
  if len ≤ᵇ 1 then predNextEnd p len x acc c else predNextStep (predNextGo p f) p len x acc c

predNextLine : List ℤ → ℕ → Coder → Maybe (List ℤ × Coder)
predNextLine p w c =
  predNextGo p w w 0 (indexᶻ p 1 ∷ []) c >>= λ { (acc , c′) → just (extendPredicted acc , c′) }

----------------------------------------------------------------------
-- 6.3  Plain line, first line of the subband.
--
-- The left neighbour of the first value is 0. For each position with at
-- least 2 left (`len`), with left = the value just decoded:
--   · left ≠ 0: read a code c; value = zigzag c.
--   · left = 0: read a run n; fill n zeros (their recorded k is 0); if
--     nothing is left the line is done. Otherwise read c and the value
--     is zigzag (c+1) (it cannot be 0).
--   After a code: k ← kNext k c 15, and that k is recorded for this position.
-- With len = 1: read c; value = zigzag c; k ← kNext k c 15; recorded.
-- The line's record of k (a list of W numbers) is used by the next line.

record PlainLine : Set where
  constructor plainLine
  field
    valuesRev : List ℤ   -- reversed values, then the pad 0 at the end
    ksRev     : List ℕ   -- reversed per-position k records
open PlainLine

pushKs : ℕ → ℕ → List ℕ → List ℕ
pushKs zero    v ks = ks
pushKs (suc n) v ks = pushKs n v (v ∷ ks)

plainTopEnd : ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)
plainTopEnd (suc zero) l c =
  readCoef c >>= λ { (code , c₁) →
    let k′ = kNext (kPar c₁) code 15
    in just (plainLine (zigzag code ∷ valuesRev l) (k′ ∷ ksRev l) , setK c₁ k′) }
plainTopEnd _ l c = just (l , c)

plainTopStep : (ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)) → ℕ → PlainLine → Coder
             → Maybe (PlainLine × Coder)
plainTopStep rec len l c =
  if not (isZero (headᶻ (valuesRev l)))
  then (readCoef c >>= λ { (code , c₁) →
          let k′ = kNext (kPar c₁) code 15
          in rec (len ∸ 1) (plainLine (zigzag code ∷ valuesRev l) (k′ ∷ ksRev l)) (setK c₁ k′) })
  else (readRun len c >>= λ { (n , c₁) →
          let len₁ = len ∸ n
              l₁   = plainLine (pushCopies n (+ 0) (valuesRev l)) (pushKs n 0 (ksRev l))
          in if len₁ ≡ᵇ 0 then just (l₁ , c₁)
             else (readCoef c₁ >>= λ { (code , c₂) →
                     let k′ = kNext (kPar c₂) code 15
                     in rec (len₁ ∸ 1) (plainLine (zigzag₁ code ∷ valuesRev l₁) (k′ ∷ ksRev l₁)) (setK c₂ k′) }) })

plainTopGo : ℕ → ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)
plainTopGo zero    len l c = if len ≤ᵇ 1 then plainTopEnd len l c else nothing
plainTopGo (suc f) len l c = if len ≤ᵇ 1 then plainTopEnd len l c else plainTopStep (plainTopGo f) len l c

-- The extended form of a plain line has 0 at both ends.
extendPlain : List ℤ → List ℤ
extendPlain valsRev = reverse valsRev ++ (+ 0 ∷ [])

-- Result: (extended line, k record in position order, state).
plainTopLine : ℕ → Coder → Maybe (List ℤ × List ℕ × Coder)
plainTopLine w c =
  plainTopGo w w (plainLine (+ 0 ∷ []) []) c >>= λ { (l , c′) →
    just (extendPlain (valuesRev l) , reverse (ksRev l) , c′) }

----------------------------------------------------------------------
-- 6.4  Plain line, later lines.
--
-- `P` is the extended line above (0 at both ends) and `K` its record of
-- k, one number per position. Position i runs from 0; while at least two
-- positions are left (len = W − i ≥ 2), with left = the value just
-- decoded (0 before the first), a, b = P at places i+2 and i+1
-- (above-right, above; the above-left is not looked at):
--   · if any of left, a, b is nonzero: read c; value = zigzag c;
--       k₁ = kNext k c (no cap);  then
--       k ← (K[i+1] ≤ k₁ + 1  ?  (k₁ ≥ 15 ? 15 : k₁)  :  k₁ + 1);
--     k is recorded for position i.
--   · all three zero: read a run n; fill n zeros (recorded k = 0); i += n.
--       – with fewer than 2 positions left now: if exactly one is left
--         read c, value zigzag (c+1), k ← kNext k c 15, recorded; the line
--         is done (also if none is left);
--       – otherwise read c, value zigzag (c+1), k₁ = kNext k c (no cap),
--         k ← the rule above with K[i+1] (the new i), recorded.
-- If the loop ends with exactly one position left (len = 1), that position
-- is read as a plain symbol: read c; value = zigzag c; k ← kNext k c 15; recorded.

adjustK : ℕ → ℕ → ℕ
adjustK kAbove k₁ = if kAbove <ᵇ (k₁ + 2) then (if 15 ≤ᵇ k₁ then 15 else k₁) else suc k₁

plainNextEnd : ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)
plainNextEnd (suc zero) l c =
  readCoef c >>= λ { (code , c₁) →
    let k′ = kNext (kPar c₁) code 15
    in just (plainLine (zigzag code ∷ valuesRev l) (k′ ∷ ksRev l) , setK c₁ k′) }
plainNextEnd _ l c = just (l , c)

plainNextStep : (ℕ → ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)) → List ℤ → List ℕ → ℕ → ℕ → PlainLine → Coder
              → Maybe (PlainLine × Coder)
plainNextStep rec p kk len i l c =
  let a = indexᶻ p (suc (suc i)) ; b = indexᶻ p (suc i) ; left = headᶻ (valuesRev l)
  in if not (isZero a ∧ isZero b ∧ isZero left)
     then (readCoef c >>= λ { (code , c₁) →
             let k′ = adjustK (indexℕ kk (suc i)) (kNext (kPar c₁) code 0)
             in rec (len ∸ 1) (suc i) (plainLine (zigzag code ∷ valuesRev l) (k′ ∷ ksRev l)) (setK c₁ k′) })
     else (readRun len c >>= λ { (n , c₁) →
             let len₁ = len ∸ n
                 i₁   = i + n
                 l₁   = plainLine (pushCopies n (+ 0) (valuesRev l)) (pushKs n 0 (ksRev l))
             in if len₁ ≤ᵇ 1
                then (if len₁ ≡ᵇ 1
                      then (readCoef c₁ >>= λ { (code , c₂) →
                              let k′ = kNext (kPar c₂) code 15
                              in just (plainLine (zigzag₁ code ∷ valuesRev l₁) (k′ ∷ ksRev l₁) , setK c₂ k′) })
                      else just (l₁ , c₁))
                else (readCoef c₁ >>= λ { (code , c₂) →
                        let k′ = adjustK (indexℕ kk (suc i₁)) (kNext (kPar c₂) code 0)
                        in rec (len₁ ∸ 1) (suc i₁) (plainLine (zigzag₁ code ∷ valuesRev l₁) (k′ ∷ ksRev l₁)) (setK c₂ k′) }) })

plainNextGo : List ℤ → List ℕ → ℕ → ℕ → ℕ → PlainLine → Coder → Maybe (PlainLine × Coder)
plainNextGo p kk zero    len i l c = if len ≤ᵇ 1 then plainNextEnd len l c else nothing
plainNextGo p kk (suc f) len i l c =
  if len ≤ᵇ 1 then plainNextEnd len l c else plainNextStep (plainNextGo p kk f) p kk len i l c

plainNextLine : List ℤ → List ℕ → ℕ → Coder → Maybe (List ℤ × List ℕ × Coder)
plainNextLine p kk w c =
  plainNextGo p kk w w 0 (plainLine (+ 0 ∷ []) []) c >>= λ { (l , c′) →
    just (extendPlain (valuesRev l) , reverse (ksRev l) , c′) }

-- Worked examples for the four line codes. Each stream below is exactly the bits one
-- line consumes (nothing is left over); the results were obtained from the
-- program that decoded the sample files. `pt` = predicted first line, `pn` =
-- predicted later line, `lt` = plain first line, `ln` = plain later line;
-- the first of each pair has a run, the others none (and `pn0`, `ln0` start in a flat area).

lineTest-pt0 : predTopLine 9 (coder (bitsOfString "0110101000010010000100001100000100") 0 0) ≡ just (((+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (-[1+ 1 ]) ∷ (+ 0) ∷ (+ 2) ∷ (-[1+ 1 ]) ∷ (+ 8) ∷ (+ 9) ∷ []) , coder [] 3 0)
lineTest-pt0 = refl

lineTest-pt1 : predTopLine 9 (coder (bitsOfString "0100000001000101101101010010010100011101") 0 0) ≡ just (((+ 0) ∷ (+ 0) ∷ (+ 3) ∷ (-[1+ 3 ]) ∷ (-[1+ 5 ]) ∷ (-[1+ 8 ]) ∷ (-[1+ 4 ]) ∷ (-[1+ 5 ]) ∷ (-[1+ 9 ]) ∷ (-[1+ 10 ]) ∷ (-[1+ 9 ]) ∷ []) , coder [] 1 0)
lineTest-pt1 = refl

lineTest-pn0 : predNextLine ((+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 6) ∷ (+ 8) ∷ (+ 8) ∷ (+ 8) ∷ (+ 8) ∷ (+ 9) ∷ []) 8 (coder (bitsOfString "1110011100000010000100101") 2 3) ≡ just (((+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 6) ∷ (+ 12) ∷ (+ 18) ∷ (+ 17) ∷ (+ 18) ∷ []) , coder [] 1 4)
lineTest-pn0 = refl

lineTest-pn1 : predNextLine ((+ 3) ∷ (+ 4) ∷ (+ 2) ∷ (+ 7) ∷ (+ 6) ∷ (+ 6) ∷ (+ 9) ∷ (+ 8) ∷ (+ 5) ∷ (+ 1) ∷ (+ 0) ∷ []) 9 (coder (bitsOfString "011010100001001000010000110000010010100100") 2 3) ≡ just (((+ 4) ∷ (+ 7) ∷ (+ 4) ∷ (+ 15) ∷ (+ 14) ∷ (+ 16) ∷ (+ 12) ∷ (+ 16) ∷ (+ 10) ∷ (+ 10) ∷ (+ 11) ∷ []) , coder [] 2 3)
lineTest-pn1 = refl

lineTest-pn2 : predNextLine ((+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 5) ∷ (+ 6) ∷ (+ 8) ∷ (+ 8) ∷ (+ 8) ∷ (+ 8) ∷ (+ 9) ∷ []) 8 (coder (bitsOfString "011010100001001000010000110000010") 2 3) ≡ just (((+ 5) ∷ (+ 6) ∷ (+ 6) ∷ (+ 6) ∷ (+ 8) ∷ (+ 9) ∷ (+ 12) ∷ (+ 8) ∷ (+ 13) ∷ (+ 14) ∷ []) , coder [] 2 3)
lineTest-pn2 = refl

lineTest-lt0 : plainTopLine 9 (coder (bitsOfString "1110011100000010000100101") 0 0) ≡ just (((+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 1) ∷ (+ 0) ∷ (+ 0) ∷ (+ 3) ∷ (+ 4) ∷ (-[1+ 2 ]) ∷ (+ 0) ∷ []) , (0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 2 ∷ 2 ∷ []) , coder [] 2 0)
lineTest-lt0 = refl

lineTest-lt1 : plainTopLine 9 (coder (bitsOfString "01101010000100100001000011000001001") 0 0) ≡ just (((+ 0) ∷ (-[1+ 0 ]) ∷ (+ 0) ∷ (-[1+ 0 ]) ∷ (-[1+ 0 ]) ∷ (+ 2) ∷ (+ 2) ∷ (+ 3) ∷ (+ 7) ∷ (-[1+ 16 ]) ∷ (+ 0) ∷ []) , (0 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 2 ∷ 3 ∷ 4 ∷ []) , coder [] 4 0)
lineTest-lt1 = refl

lineTest-ln0 : plainNextLine ((+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ []) (2 ∷ 2 ∷ 3 ∷ 3 ∷ 4 ∷ 4 ∷ 1 ∷ 1 ∷ []) 8 (coder (bitsOfString "100110101010010101111000101111100") 2 1) ≡ just (((+ 0) ∷ (+ 0) ∷ (-[1+ 3 ]) ∷ (-[1+ 0 ]) ∷ (+ 2) ∷ (+ 1) ∷ (-[1+ 3 ]) ∷ (-[1+ 13 ]) ∷ (+ 6) ∷ (+ 0) ∷ []) , (0 ∷ 2 ∷ 2 ∷ 3 ∷ 3 ∷ 3 ∷ 4 ∷ 4 ∷ []) , coder [] 4 0)
lineTest-ln0 = refl

lineTest-ln1 : plainNextLine ((+ 0) ∷ (+ 3) ∷ (+ 0) ∷ (+ 0) ∷ (-[1+ 1 ]) ∷ (+ 0) ∷ (+ 5) ∷ (+ 1) ∷ (+ 0) ∷ (+ 0) ∷ []) (1 ∷ 2 ∷ 3 ∷ 4 ∷ 5 ∷ 6 ∷ 7 ∷ 8 ∷ []) 8 (coder (bitsOfString "0110101000010010000100001100000100101001001101") 2 1) ≡ just (((+ 0) ∷ (+ 3) ∷ (-[1+ 0 ]) ∷ (+ 8) ∷ (+ 0) ∷ (+ 4) ∷ (+ 12) ∷ (-[1+ 34 ]) ∷ (-[1+ 70 ]) ∷ (+ 0) ∷ []) , (2 ∷ 2 ∷ 3 ∷ 3 ∷ 4 ∷ 5 ∷ 6 ∷ 6 ∷ []) , coder [] 6 1)
lineTest-ln1 = refl

lineTest-ln2 : plainNextLine ((+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ (+ 0) ∷ []) (2 ∷ 2 ∷ 3 ∷ 3 ∷ 4 ∷ 4 ∷ 1 ∷ 1 ∷ []) 8 (coder (bitsOfString "01101010000100100001000011000001001010010") 2 1) ≡ just (((+ 0) ∷ (-[1+ 1 ]) ∷ (-[1+ 0 ]) ∷ (+ 8) ∷ (+ 0) ∷ (-[1+ 0 ]) ∷ (+ 6) ∷ (-[1+ 12 ]) ∷ (+ 9) ∷ (+ 0) ∷ []) , (2 ∷ 2 ∷ 3 ∷ 3 ∷ 3 ∷ 3 ∷ 4 ∷ 4 ∷ []) , coder [] 4 1)
lineTest-ln2 = refl

------------------------------------------------------------------------
-- 6.5  A whole subband, and its quantization index.
--
-- Lines are decoded from the first to the last, each from the state left
-- by the one before. When the subband header says the quantization index
-- is "adaptive" (§3: the adaptive flag of an old-style subband header, and no
-- tile quantization map), each line is preceded by a small update of that
-- index read from the same stream: a code word with escape at 23 zeros
-- followed by 8 bits (`escapeCode 23 8 kq`), then
--   q ← q + zigzag c,   kq ← kNext kq c (no cap);
-- the update fails (the file is refused) if kq rises above 7. kq starts at 0.

data LineCode : Set where
  predicted plain : LineCode

record BandState : Set where
  constructor bandState
  field
    bcoder : Coder
    above  : Maybe (List ℤ)   -- extended line above, none on the first line
    kAbove : List ℕ           -- plain lines: the k record of the line above
    qIndex : ℤ                -- current quantization index
    kQ     : ℕ                -- parameter of the index updates
open BandState

-- Read the index update that precedes a line.
readQUpdate : BandState → Maybe BandState
readQUpdate st =
  escapeCode 23 8 (kQ st) (stream (bcoder st)) >>= λ { (c , r) →
    let kq′ = kNext (kQ st) c 0
    in if 7 <ᵇ kq′ then nothing
       else just (bandState (coder r (kPar (bcoder st)) (runPar (bcoder st))) (above st) (kAbove st) (qIndex st +ᶻ zigzag c) kq′) }

-- One line (without the index update). Gives the W values and the next state.
decodeLine : LineCode → ℕ → BandState → Maybe (List ℤ × BandState)
decodeLine predicted w st with above st
... | nothing = predTopLine w (bcoder st) >>= λ { (ext , c) →
                  just (take w (drop 1 ext) , bandState c (just ext) (kAbove st) (qIndex st) (kQ st)) }
... | just p  = predNextLine p w (bcoder st) >>= λ { (ext , c) →
                  just (take w (drop 1 ext) , bandState c (just ext) (kAbove st) (qIndex st) (kQ st)) }
decodeLine plain w st with above st
... | nothing = plainTopLine w (bcoder st) >>= λ { (ext , ks , c) →
                  just (take w (drop 1 ext) , bandState c (just ext) ks (qIndex st) (kQ st)) }
... | just p  = plainNextLine p (kAbove st) w (bcoder st) >>= λ { (ext , ks , c) →
                  just (take w (drop 1 ext) , bandState c (just ext) ks (qIndex st) (kQ st)) }

-- All H lines of a subband: each with the quantization index in force
-- for it. `adaptive` says whether the index is updated before each line.
decodeRows : LineCode → Bool → ℕ → ℕ → BandState → Maybe (List (ℤ × List ℤ))
decodeRows code adaptive w zero      st = just []
decodeRows code adaptive w (suc rows) st =
  (if adaptive then readQUpdate st else just st) >>= λ st₁ →
  decodeLine code w st₁ >>= λ { (line , st₂) →
  decodeRows code adaptive w rows st₂ >>= λ rest →
  just ((qIndex st₂ , line) ∷ rest) }

-- Start state of a subband: the whole data as bits, k = s = 0.
startBand : Bits → ℤ → BandState
startBand bs q = bandState (coder bs 0 0) nothing [] q 0

------------------------------------------------------------------------
-- 7  Quantization: from decoded value to coefficient.
--
-- Subband 0 of a lossless image (no wavelet levels, §2.1) is not quantized at all.
-- In a lossy image every decoded value is multiplied by a step; there
-- are two ways to find the step.
--
-- (a) Index per subband (old-style subband headers, no quantization map
--     in the tile). q is the index of §6.5 (its start value is in the
--     subband header). The multiplier is
--       stepBase (q mod 6) >> (6 − q div 6)        for 0 ≤ q ≤ 35,
--     applied to every value of the subband. (q = 6 gives 1: lossless
--     quality; q = 4, the usual start value, gives 1 too.)
--     UNVERIFIED: no sample has q ≥ 36, where the natural reading
--     overflows 32 bits; and no sample has the adaptive flag. A reader
--     should refuse a q outside 0..35.
--
-- (b) A quantization map (new-style subband headers; the tile carries a
--     map of indices, §7.2). The multiplier of the value at column i, row r
--     of a subband is
--       clamp 1 1474560 (qBase + ((table[row′][col′] · qMult) >> 3))
--     where qBase and qMult come from the subband header and the table
--     entry is found as described in §7.3.

oldMultiplier : ℤ → Maybe ℕ
oldMultiplier (+ q) =
  if 35 <ᵇ q then nothing
  else just (shrℕ (indexℕ stepBase (modℕ q 6)) (6 ∸ divℕ q 6))
oldMultiplier -[1+ _ ] = nothing

dequantOld : ℕ → List ℤ → List ℤ
dequantOld m line = map (λ v → v *ᶻ (+ m)) line

-- 7.1 examples
oldMultiplier-examples :
  (oldMultiplier (+ 4) ≡ just 1) × (oldMultiplier (+ 6) ≡ just 1) × (oldMultiplier (+ 16) ≡ just 4)
  × (oldMultiplier (+ 32) ≡ just 25) × (oldMultiplier (+ 36) ≡ nothing)
oldMultiplier-examples = refl , refl , refl , refl , refl

-- 7.2 The quantization map of a tile (new-style files).
--
-- The map is stored at the start of the tile's data (`qpBytes` long, §3).
-- It is a grid of qw = ceil(w/8) columns and qh = ceil(h/2) rows (w, h =
-- the tile's plane width and height), one index per 8 × 2 block of the
-- plane, coded like an image: row by row, each value as
--   prediction + zigzag c
-- with a code word of `escapeCode 23 8 k`, k starting at 0 and carried
-- across lines, and  k ← kNext k c 7  (cap 7). The first row predicts
-- each value from the one on its left (the first from 0). The other rows
-- use `predict` with the left value, the value above, dH = above − above-
-- left and dV = above-left − left, on the extended line above (pad = value
-- above the first value, end = last + 1, as in §6.2, and the pad of the
-- first row is 0); the update of k uses `steer c (next above − above)`
-- except at the last position of the row where it uses c alone.
-- Every decoded value is increased by 4 to give the index.

qpTopGo : ℕ → List ℤ → ℕ → Bits → Maybe (List ℤ × ℕ × Bits)
qpTopGo zero    acc k bs = just (acc , k , bs)
qpTopGo (suc n) acc k bs =
  escapeCode 23 8 k bs >>= λ { (c , r) → qpTopGo n ((headᶻ acc +ᶻ zigzag c) ∷ acc) (kNext k c 7) r }

qpNextGo : List ℤ → ℕ → ℕ → List ℤ → ℕ → Bits → Maybe (List ℤ × ℕ × Bits)
qpNextGo p zero    x acc k bs = just (acc , k , bs)
qpNextGo p (suc n) x acc k bs =
  escapeCode 23 8 k bs >>= λ { (c , r) →
    let left = headᶻ acc ; p0 = indexᶻ p x ; p1 = indexᶻ p (suc x) ; p2 = indexᶻ p (suc (suc x))
        v    = predict left p1 (p1 -ᶻ p0) (p0 -ᶻ left) +ᶻ zigzag c
        k′   = if n ≡ᵇ 0 then kNext k c 7 else kNext k (steer c (p2 -ᶻ p1)) 7
    in qpNextGo p n (suc x) (v ∷ acc) k′ r }

-- rows of extended lines, from the last row to the first (reversed), then
-- the index grid is  map (map (+ 4))  of the plain rows.
qpRowsGo : ℕ → ℕ → Maybe (List ℤ) → ℕ → ℕ → Bits → Maybe (List (List ℤ))
qpRowsGo zero    qw prev k first bs = just []
qpRowsGo (suc r) qw prev k first bs with prev
... | nothing =
  qpTopGo qw (+ 0 ∷ []) k bs >>= λ { (acc , k′ , bs′) →
    let ext = extendPredicted acc in
    qpRowsGo r qw (just ext) k′ first bs′ >>= λ rest → just (take qw (drop 1 ext) ∷ rest) }
... | just p =
  qpNextGo p qw 0 (indexᶻ p 1 ∷ []) k bs >>= λ { (acc , k′ , bs′) →
    let ext = extendPredicted acc in
    qpRowsGo r qw (just ext) k′ first bs′ >>= λ rest → just (take qw (drop 1 ext) ∷ rest) }

-- The grid of indices (qh rows of qw columns); every index must be ≥ 0.
qpGrid : ℕ → ℕ → Bits → Maybe (List (List ℕ))
qpGrid w h bs =
  qpRowsGo (ceilHalf h) (divℕ (w + 7) 8) nothing 0 0 bs >>= λ rows → nonNeg rows
  where
    toℕ : ℤ → Maybe ℕ
    toℕ (+ n)      = just (n + 4)
    toℕ -[1+ n ]   = if 3 <ᵇ n then nothing else just (3 ∸ n)
    row : List ℤ → Maybe (List ℕ)
    row []       = just []
    row (x ∷ xs) = toℕ x >>= λ a → row xs >>= λ b → just (a ∷ b)
    nonNeg : List (List ℤ) → Maybe (List (List ℕ))
    nonNeg []        = just []
    nonNeg (r ∷ rs)  = row r >>= λ a → nonNeg rs >>= λ b → just (a ∷ b)

-- 7.3 From indices to steps.
-- A tile with L wavelet levels (1..3) has one table of steps per level,
-- numbered 0 (coarsest) to L−1 (finest); level l is also used by
-- subband 0 when l = 0 (so subband 0 and the three subbands of the
-- coarsest level share table 0), and by the three subbands 3l+1..3l+3 of level l.
-- Table l has qw columns and ceil(h / 2^(L−l)) rows. Row r is built from the
-- g = 2^(L−1−l) rows  g·r, …, g·r+g−1  of the grid (a row index past the
-- last grid row reads the last grid row): per column, the sum of the g
-- indices is divided by g (rounding down) and then converted:
--   index u ↦ stepBase (u mod 6) << (u div 6 − 6)   if u div 6 ≥ 6,
--             stepBase (u mod 6) >> (6 − u div 6)   otherwise.

indexToStep : ℕ → ℕ
indexToStep u =
  let q = divℕ u 6 ; r = modℕ u 6
  in if 6 ≤ᵇ q then (indexℕ stepBase r) * pow2 (q ∸ 6) else shrℕ (indexℕ stepBase r) (6 ∸ q)

-- the grid row at index i, repeating the last row past the end
gridRow : List (List ℕ) → ℕ → List ℕ
gridRow []              _       = []
gridRow (r ∷ [])        _       = r
gridRow (r ∷ r′ ∷ rs)   zero    = r
gridRow (r ∷ r′ ∷ rs)   (suc i) = gridRow (r′ ∷ rs) i

-- sum, column by column, of `count` grid rows starting at row `first`
sumRows : List (List ℕ) → ℕ → ℕ → List ℕ
sumRows grid first zero      = []
sumRows grid first (suc n)   = addRows (gridRow grid first) (sumRows grid (suc first) n)
  where
    addRows : List ℕ → List ℕ → List ℕ
    addRows []       ys       = ys
    addRows xs       []       = xs
    addRows (x ∷ xs) (y ∷ ys) = (x + y) ∷ addRows xs ys

-- Table with `rows` rows, each built from g grid rows.
stepTable : List (List ℕ) → ℕ → ℕ → List (List ℕ)
stepTable grid g rows = go 0 rows
  where
    go : ℕ → ℕ → List (List ℕ)
    go r zero     = []
    go r (suc n)  = map (λ s → indexToStep (divℕ s g)) (sumRows grid (g * r) g) ∷ go (suc r) n

-- The tables of a tile with `levels` levels (h = the tile's plane height):
-- table l (0 = coarsest) groups g = 2^(levels−1−l) grid rows and has
-- ceil(h / 2^(levels−l)) rows.
stepTables : ℕ → ℕ → List (List ℕ) → List (List (List ℕ))
stepTables levels h grid = go levels
  where
    go : ℕ → List (List (List ℕ))
    go zero    = []
    go (suc n) = stepTable grid (pow2 n) (divℕ (h + pow2 (suc n) ∸ 1) (pow2 (suc n))) ∷ go n

-- Which row of the table serves line r (0-based) of a subband with H rows
-- and `rs`, `re` extra rows at the start and end (§4):
tableRow : ℕ → ℕ → ℕ → ℕ → ℕ
tableRow r h rs re =
  if r <ᵇ rs then 0 else (if r <ᵇ (h ∸ re) then r ∸ re else h ∸ re ∸ rs ∸ 1)

-- Which column of the table serves column i of a subband of width W with
-- `cs`, `ce` extra columns at the start and end, and level shift `ls`
-- (3 − (depth from the finest + 1) for a detail subband; 3 − L for subband 0):
tableCol : ℕ → ℕ → ℕ → ℕ → ℕ → ℕ
tableCol i w cs ce ls =
  if i <ᵇ cs then 0
  else (if i <ᵇ (w ∸ ce) then shrℕ (i ∸ cs) ls else shrℕ (w ∸ ce ∸ cs ∸ 1) ls)

-- The multiplier at one position.
mapMultiplier : ℤ → ℕ → ℕ → ℤ
mapMultiplier qBase qMult step = clampᶻ (+ 1) (+ 1474560) (qBase +ᶻ (+ shrℕ (step * qMult) 3))

dequantMap : ℤ → ℕ → List ℕ → ℕ → ℕ → ℕ → ℕ → List ℤ → List ℤ
dequantMap qBase qMult tableLine w cs ce ls line = go 0 line
  where
    go : ℕ → List ℤ → List ℤ
    go i []       = []
    go i (v ∷ vs) = (v *ᶻ mapMultiplier qBase qMult (indexℕ tableLine (tableCol i w cs ce ls))) ∷ go (suc i) vs

-- Worked example: a tile 24 wide and 10 high (plane units) has a grid of
-- 3 columns and 5 rows; its map is exactly these 57 bits. With three
-- levels the steps are one table of 2 rows (groups of 4 grid rows), one
-- of 3 rows (groups of 2) and one of 5 rows.
qpTest-grid : qpGrid 24 10 (bitsOfString "000010010111001001110000101100110001000010011000100000100") ≡ just ((6 ∷ 8 ∷ 7 ∷ []) ∷ (6 ∷ 9 ∷ 6 ∷ []) ∷ (6 ∷ 12 ∷ 10 ∷ []) ∷ (9 ∷ 16 ∷ 18 ∷ []) ∷ (10 ∷ 20 ∷ 26 ∷ []) ∷ [])
qpTest-grid = refl

qpTest-steps : stepTables 3 10 ((6 ∷ 8 ∷ 7 ∷ []) ∷ (6 ∷ 9 ∷ 6 ∷ []) ∷ (6 ∷ 12 ∷ 10 ∷ []) ∷ (9 ∷ 16 ∷ 18 ∷ []) ∷ (10 ∷ 20 ∷ 26 ∷ []) ∷ []) ≡ (((1 ∷ 2 ∷ 2 ∷ []) ∷ (2 ∷ 6 ∷ 12 ∷ []) ∷ []) ∷ ((1 ∷ 1 ∷ 1 ∷ []) ∷ (1 ∷ 3 ∷ 3 ∷ []) ∷ (2 ∷ 6 ∷ 12 ∷ []) ∷ []) ∷ ((1 ∷ 1 ∷ 1 ∷ []) ∷ (1 ∷ 1 ∷ 1 ∷ []) ∷ (1 ∷ 2 ∷ 2 ∷ []) ∷ (1 ∷ 4 ∷ 5 ∷ []) ∷ (2 ∷ 6 ∷ 12 ∷ []) ∷ []) ∷ [])
qpTest-steps = refl

------------------------------------------------------------------------
-- 4  Tiles and the geometry of subbands.
--
-- The mosaic is split into planes (§9): four arrays, one per color
-- channel, each half the mosaic's width and height. Every plane is
-- cut into the same grid of tiles: tiles are `tileW` × `tileH` (also in
-- plane units; the header gives mosaic units, halve them), except those
-- in the last column and the last row, which take what is left. Tiles are
-- numbered row by row, left to right. Each tile-plane is coded and
-- decoded on its own.
--
-- A tile knows which of its four sides have a neighbour tile. With
-- wavelets (levels ≥ 1) the subbands of a tile carry a few columns/rows
-- of the neighbour's coefficients, so that the inverse transform of the
-- tile does not need the neighbour's output: "overlap". A side with no
-- neighbour is mirrored instead (§8).

record Side : Set where
  constructor side
  field
    hasLeft hasRight hasTop hasBottom : Bool
open Side

-- number of tiles in a row or column: ceil(size / tile)
tileCount : ℕ → ℕ → ℕ
tileCount size tile = divℕ (size + tile ∸ 1) tile

-- Tile column c of cols, row r of rows.
tileSide : ℕ → ℕ → ℕ → ℕ → Side
tileSide cols rows c r =
  side (if 1 <ᵇ cols then 0 <ᵇ c else false) (if 1 <ᵇ cols then suc c <ᵇ cols else false)
       (if 1 <ᵇ rows then 0 <ᵇ r else false) (if 1 <ᵇ rows then suc r <ᵇ rows else false)

-- Width (or height) of tile number c: all but the last are `tile`.
tileExtent : ℕ → ℕ → ℕ → ℕ → ℕ
tileExtent size tile count c = if suc c <ᵇ count then tile else size ∸ (tile * (count ∸ 1))

-- Where one subband sits: its size and the numbers of extra columns /
-- rows at its start (left, top) and end (right, bottom) that come from
-- neighbour tiles. Only the quantization map (§7.3) looks at the extras
-- separately; the transform just uses the sizes.
record Box : Set where
  constructor box
  field
    bw bh : ℕ      -- width and height of the subband array, extras included
    cs ce : ℕ      -- extra columns at the start and the end
    rs re : ℕ      -- extra rows at the start and the end
open Box

-- n halved `d` times, rounding up each time
halvings : ℕ → ℕ → ℕ
halvings n zero    = n
halvings n (suc d) = halvings (ceilHalf n) d

parity : ℕ → ℕ
parity n = if odd n then 1 else 0

flag : Bool → ℕ → ℕ
flag b n = if b then n else 0

-- The three detail subbands of the level at depth d (d = 0 is the
-- finest level), in the order HL, LH, HH, for a tile-plane of w × h with
-- L levels. "HL" is high-pass across, low-pass down; "LH" the opposite.
-- wd, hd are the size the level starts from (w, h halved d times).
levelBoxes : ℕ → ℕ → ℕ → Side → ℕ → List Box
levelBoxes levels w h s d =
  let wd = halvings w d ; hd = halvings h d
      bw′ = ceilHalf wd ; bh′ = ceilHalf hd
      oddW = parity wd ; oddH = parity hd
      ex₀ = flag (hasRight s) (overlapAt levels (mod8 w) (2 * d)) + flag (hasLeft s) 1
      ex₁ = flag (hasRight s) (overlapAt levels (mod8 w) (suc (2 * d)))
      hx₀ = flag (hasBottom s) (overlapAt levels (mod8 h) (2 * d)) + flag (hasTop s) 1
      hx₁ = flag (hasBottom s) (overlapAt levels (mod8 h) (suc (2 * d)))
      c₀ = flag (hasLeft s) 1 ; r₀ = flag (hasTop s) 1
  in box (bw′ + ex₀ ∸ oddW) (bh′ + hx₁) c₀ (ex₀ ∸ c₀) 0 hx₁           -- HL
   ∷ box (bw′ + ex₁) (bh′ + hx₀ ∸ oddH) 0 ex₁ r₀ (hx₀ ∸ r₀)           -- LH
   ∷ box (bw′ + ex₀ ∸ oddW) (bh′ + hx₀ ∸ oddH) c₀ (ex₀ ∸ c₀) r₀ (hx₀ ∸ r₀) -- HH
   ∷ []

-- depths from levels−1 (the coarsest level) down to 0
depthsCoarseFirst : ℕ → List ℕ
depthsCoarseFirst zero    = []
depthsCoarseFirst (suc n) = n ∷ depthsCoarseFirst n

concatBoxes : List (List Box) → List Box
concatBoxes []         = []
concatBoxes (b ∷ bs)   = b ++ concatBoxes bs

-- All subbands of a tile-plane, in the order they appear in the data:
-- subband 0 (the lowest band, "LL"), then for each level from the coarsest
-- to the finest the three detail subbands HL, LH, HH. 3·L + 1 in all.
-- Without wavelets (L = 0) there is only subband 0, w × h, with no extras.
waveletBoxes : ℕ → ℕ → ℕ → Side → List Box
waveletBoxes levels w h s =
  box (halvings w levels + flag (hasRight s) (overlapAt levels (mod8 w) (2 * levels ∸ 1)))
      (halvings h levels + flag (hasBottom s) (overlapAt levels (mod8 h) (2 * levels ∸ 1)))
      0 (flag (hasRight s) (overlapAt levels (mod8 w) (2 * levels ∸ 1))) 0
      (flag (hasBottom s) (overlapAt levels (mod8 h) (2 * levels ∸ 1)))
  ∷ concatBoxes (map (levelBoxes levels w h s) (depthsCoarseFirst levels))

subbandBoxes : ℕ → ℕ → ℕ → Side → List Box
subbandBoxes zero    w h s = box w h 0 0 0 0 ∷ []
subbandBoxes (suc l) w h s = waveletBoxes (suc l) w h s

-- Size of the array that the inverse transform at level k (0 = coarsest)
-- must produce: the tile's own size at the finest level; otherwise the
-- size of the low-pass side of the next finer level, that is the width
-- of its LH subband and the height of its HL subband (extras included).
levelOutput : ℕ → ℕ → ℕ → Side → ℕ → ℕ × ℕ
levelOutput levels w h s k =
  if suc k ≡ᵇ levels then (w , h)
  else (let bs = subbandBoxes levels w h s in (bw (nth bs (3 * suc k + 2)) , bh (nth bs (3 * suc k + 1))))
  where
    nth : List Box → ℕ → Box
    nth []        _       = box 0 0 0 0 0 0
    nth (x ∷ _)   zero    = x
    nth (_ ∷ xs)  (suc i) = nth xs i

boxTuple : Box → ℕ × ℕ × ℕ × ℕ × ℕ × ℕ
boxTuple (box a b c d e f) = a , b , c , d , e , f

tuples : List Box → List (ℕ × ℕ × ℕ × ℕ × ℕ × ℕ)
tuples = map boxTuple

-- Worked examples of the geometry (checked against the sample files, whose tiles
-- are 1088 or 1722 wide; the other sizes exercise every residue class).

geomTest-0 : tuples (subbandBoxes 3 1088 1425 (side false false false false)) ≡ ((136 , 179 , 0 , 0 , 0 , 0) ∷ (136 , 179 , 0 , 0 , 0 , 0) ∷ (136 , 178 , 0 , 0 , 0 , 0) ∷ (136 , 178 , 0 , 0 , 0 , 0) ∷ (272 , 357 , 0 , 0 , 0 , 0) ∷ (272 , 356 , 0 , 0 , 0 , 0) ∷ (272 , 356 , 0 , 0 , 0 , 0) ∷ (544 , 713 , 0 , 0 , 0 , 0) ∷ (544 , 712 , 0 , 0 , 0 , 0) ∷ (544 , 712 , 0 , 0 , 0 , 0) ∷ [])
geomTest-0 = refl

geomOut-0 : map (levelOutput 3 1088 1425 (side false false false false)) (0 ∷ 1 ∷ 2 ∷ []) ≡ ((272 , 357) ∷ (544 , 713) ∷ (1088 , 1425) ∷ [])
geomOut-0 = refl

geomTest-1 : tuples (subbandBoxes 3 1088 1425 (side false true false false)) ≡ ((137 , 179 , 0 , 1 , 0 , 0) ∷ (137 , 179 , 0 , 1 , 0 , 0) ∷ (137 , 178 , 0 , 1 , 0 , 0) ∷ (137 , 178 , 0 , 1 , 0 , 0) ∷ (273 , 357 , 0 , 1 , 0 , 0) ∷ (273 , 356 , 0 , 1 , 0 , 0) ∷ (273 , 356 , 0 , 1 , 0 , 0) ∷ (545 , 713 , 0 , 1 , 0 , 0) ∷ (545 , 712 , 0 , 1 , 0 , 0) ∷ (545 , 712 , 0 , 1 , 0 , 0) ∷ [])
geomTest-1 = refl

geomOut-1 : map (levelOutput 3 1088 1425 (side false true false false)) (0 ∷ 1 ∷ 2 ∷ []) ≡ ((273 , 357) ∷ (545 , 713) ∷ (1088 , 1425) ∷ [])
geomOut-1 = refl

geomTest-2 : tuples (subbandBoxes 3 1088 1425 (side true false false false)) ≡ ((136 , 179 , 0 , 0 , 0 , 0) ∷ (137 , 179 , 1 , 0 , 0 , 0) ∷ (136 , 178 , 0 , 0 , 0 , 0) ∷ (137 , 178 , 1 , 0 , 0 , 0) ∷ (273 , 357 , 1 , 0 , 0 , 0) ∷ (272 , 356 , 0 , 0 , 0 , 0) ∷ (273 , 356 , 1 , 0 , 0 , 0) ∷ (545 , 713 , 1 , 0 , 0 , 0) ∷ (544 , 712 , 0 , 0 , 0 , 0) ∷ (545 , 712 , 1 , 0 , 0 , 0) ∷ [])
geomTest-2 = refl

geomOut-2 : map (levelOutput 3 1088 1425 (side true false false false)) (0 ∷ 1 ∷ 2 ∷ []) ≡ ((272 , 357) ∷ (544 , 713) ∷ (1088 , 1425) ∷ [])
geomOut-2 = refl

geomTest-3 : tuples (subbandBoxes 3 1088 1425 (side true true false false)) ≡ ((137 , 179 , 0 , 1 , 0 , 0) ∷ (138 , 179 , 1 , 1 , 0 , 0) ∷ (137 , 178 , 0 , 1 , 0 , 0) ∷ (138 , 178 , 1 , 1 , 0 , 0) ∷ (274 , 357 , 1 , 1 , 0 , 0) ∷ (273 , 356 , 0 , 1 , 0 , 0) ∷ (274 , 356 , 1 , 1 , 0 , 0) ∷ (546 , 713 , 1 , 1 , 0 , 0) ∷ (545 , 712 , 0 , 1 , 0 , 0) ∷ (546 , 712 , 1 , 1 , 0 , 0) ∷ [])
geomTest-3 = refl

geomOut-3 : map (levelOutput 3 1088 1425 (side true true false false)) (0 ∷ 1 ∷ 2 ∷ []) ≡ ((273 , 357) ∷ (545 , 713) ∷ (1088 , 1425) ∷ [])
geomOut-3 = refl

geomTest-4 : tuples (subbandBoxes 3 1093 1090 (side true true true true)) ≡ ((138 , 138 , 0 , 1 , 0 , 1) ∷ (139 , 138 , 1 , 1 , 0 , 1) ∷ (138 , 139 , 0 , 1 , 1 , 2) ∷ (139 , 139 , 1 , 1 , 1 , 2) ∷ (275 , 275 , 1 , 1 , 0 , 2) ∷ (275 , 275 , 0 , 1 , 1 , 2) ∷ (275 , 275 , 1 , 1 , 1 , 2) ∷ (548 , 547 , 1 , 1 , 0 , 2) ∷ (547 , 547 , 0 , 0 , 1 , 1) ∷ (548 , 547 , 1 , 1 , 1 , 1) ∷ [])
geomTest-4 = refl

geomOut-4 : map (levelOutput 3 1093 1090 (side true true true true)) (0 ∷ 1 ∷ 2 ∷ []) ≡ ((275 , 275) ∷ (547 , 547) ∷ (1093 , 1090) ∷ [])
geomOut-4 = refl

geomTest-5 : tuples (subbandBoxes 2 1093 1090 (side false true false true)) ≡ ((274 , 274 , 0 , 0 , 0 , 1) ∷ (274 , 274 , 0 , 1 , 0 , 1) ∷ (274 , 274 , 0 , 0 , 0 , 2) ∷ (274 , 274 , 0 , 1 , 0 , 2) ∷ (547 , 547 , 0 , 1 , 0 , 2) ∷ (547 , 546 , 0 , 0 , 0 , 1) ∷ (547 , 546 , 0 , 1 , 0 , 1) ∷ [])
geomTest-5 = refl

geomOut-5 : map (levelOutput 2 1093 1090 (side false true false true)) (0 ∷ 1 ∷ []) ≡ ((547 , 547) ∷ (1093 , 1090) ∷ [])
geomOut-5 = refl

geomTest-6 : tuples (subbandBoxes 1 70 45 (side true false true false)) ≡ ((35 , 23 , 0 , 0 , 0 , 0) ∷ (36 , 23 , 1 , 0 , 0 , 0) ∷ (35 , 23 , 0 , 0 , 1 , 0) ∷ (36 , 23 , 1 , 0 , 1 , 0) ∷ [])
geomTest-6 = refl

geomOut-6 : map (levelOutput 1 70 45 (side true false true false)) (0 ∷ []) ≡ ((70 , 45) ∷ [])
geomOut-6 = refl

------------------------------------------------------------------------
-- 8  The inverse wavelet.
--
-- The transform is the reversible 5/3 lifting, applied level by level,
-- from the coarsest level (k = 0) to the finest. At level k the four
-- arrays
--     LL   (the result of level k−1, or subband 0 when k = 0),
--     HL, LH, HH   (subbands 3k+1, 3k+2, 3k+3)
-- are combined into one array of `levelOutput`'s size. The combination is
-- separable, ACROSS FIRST, then down:
--   · across: every row of LL with the same row of HL gives a "low" row;
--     every row of LH with the same row of HH gives a "high" row;
--   · down: the low rows and the high rows are combined the same way
--     along every column.
-- Both are the 1-D step `inv1` below. All arithmetic is exact integer
-- arithmetic with the floor-shifts `asr`.
--
-- `inv1 lo hi n left right` rebuilds n samples x₀ … x_{n−1} from
--   lo  – the low-pass samples (those at even positions): lo[i] ↔ x[2i];
--   hi  – the high-pass samples (odd positions) with, when `left` is
--         set, one extra sample in front (the one that belongs at
--         position −1); hi[i] ↔ x[2i+1] (shifted by one place when `left`);
--         when `right` is set the tile has a neighbour on that side, and
--         the arrays carry the extras that the formulas below read.
-- With  H(i) = high sample i  (H(−1) is the extra in front if `left`,
-- else H(0): mirror; H(i) past the last one is the last one, which can
-- only be read when `right` is not set, again a mirror):
--     e[i]  = lo[i] − ((H(i−1) + H(i) + 2) >> 2)                  even positions
--     x[2i]   = e[i]
--     x[2i+1] = H(i) + ((e[i] + e[i+1]) >> 1)                       odd positions
-- where e[i+1] past the last even position is the last e, a mirror; the
-- exception is n even with `right`: then one more e is formed from the
-- next low sample and the next two highs, as the formula says.
-- For n = 1 the only output is lo[0].
-- (The two "mirrors" are what whole-sample symmetric extension gives.)

range : ℕ → List ℕ
range n = go n 0
  where
    go : ℕ → ℕ → List ℕ
    go zero    _ = []
    go (suc k) i = i ∷ go k (suc i)

inv1 : List ℤ → List ℤ → ℕ → Bool → Bool → List ℤ
inv1 lo hi n lft rgt =
  if n ≤ᵇ 1 then take 1 lo
  else map out (range n)
  where
    nE nO : ℕ
    nE = ceilHalf n
    nO = half n
    -- H shifted by one: hs j = H(j − 1)
    hs : ℕ → ℤ
    hs j = indexClamp hi (if lft then j else j ∸ 1)
    ne : ℕ
    ne = if rgt ∧ not (odd n) then suc nE else nE
    evenAt : ℕ → ℤ
    evenAt i = indexClamp lo i -ᶻ asr (hs i +ᶻ hs (suc i) +ᶻ + 2) 2
    e : ℕ → ℤ
    e i = if i <ᵇ ne then evenAt i else evenAt (ne ∸ 1)
    o : ℕ → ℤ
    o i = hs (suc i) +ᶻ asr (e i +ᶻ e (suc i)) 1
    out : ℕ → ℤ
    out p = if odd p then o (half p) else e (half p)

-- columns ↔ rows
tailᶻ : List ℤ → List ℤ
tailᶻ []       = []
tailᶻ (_ ∷ xs) = xs

transposeN : ℕ → List (List ℤ) → List (List ℤ)
transposeN zero    _    = []
transposeN (suc n) rows = map headᶻ rows ∷ transposeN n (map tailᶻ rows)

-- One level: LL HL LH HH → array of wOut columns and hOut rows (a list of rows).
inv2 : List (List ℤ) → List (List ℤ) → List (List ℤ) → List (List ℤ) → ℕ → ℕ → Side → List (List ℤ)
inv2 ll hl lh hh wOut hOut s =
  let lowRows  = zipWith (λ a b → inv1 a b wOut (hasLeft s) (hasRight s)) ll hl
      highRows = zipWith (λ a b → inv1 a b wOut (hasLeft s) (hasRight s)) lh hh
      cols     = zipWith (λ a b → inv1 a b hOut (hasTop s) (hasBottom s))
                         (transposeN wOut lowRows) (transposeN wOut highRows)
  in transposeN hOut cols

-- All levels. `bands` are the 3L+1 subbands (each a list of rows) in the
-- order of §4; the result is the tile-plane's w × h array of coefficients
-- (for L = 0 it is subband 0 itself).
nthBand : List (List (List ℤ)) → ℕ → List (List ℤ)
nthBand []        _       = []
nthBand (b ∷ _)   zero    = b
nthBand (_ ∷ bs)  (suc i) = nthBand bs i

reconstruct : ℕ → ℕ → ℕ → Side → List (List (List ℤ)) → List (List ℤ)
reconstruct levels w h s bands = go 0 (levels ∸ 0) (nthBand bands 0)
  where
    go : ℕ → ℕ → List (List ℤ) → List (List ℤ)
    go k zero      cur = cur
    go k (suc n)   cur =
      let wh = levelOutput levels w h s k
      in go (suc k) n (inv2 cur (nthBand bands (3 * k + 1)) (nthBand bands (3 * k + 2)) (nthBand bands (3 * k + 3))
                            (proj₁ wh) (proj₂ wh) s)

-- Worked examples of the inverse transform (values from the program that decoded the samples).

inv1Test-0 : inv1 ((+ 9) ∷ (-[1+ 13 ]) ∷ (+ 17) ∷ (-[1+ 7 ]) ∷ (+ 20) ∷ []) ((+ 14) ∷ (+ 30) ∷ (+ 23) ∷ (+ 17) ∷ []) 9 false false ≡ ((+ 2) ∷ (+ 2) ∷ (-[1+ 24 ]) ∷ (+ 19) ∷ (+ 4) ∷ (+ 16) ∷ (-[1+ 17 ]) ∷ (+ 13) ∷ (+ 11) ∷ [])
inv1Test-0 = refl

inv1Test-1 : inv1 ((+ 11) ∷ (+ 29) ∷ (+ 3) ∷ (-[1+ 28 ]) ∷ (+ 23) ∷ []) ((-[1+ 0 ]) ∷ (+ 19) ∷ (+ 30) ∷ (-[1+ 14 ]) ∷ (+ 11) ∷ []) 8 false true ≡ ((+ 11) ∷ (+ 16) ∷ (+ 24) ∷ (+ 26) ∷ (-[1+ 8 ]) ∷ (+ 9) ∷ (-[1+ 32 ]) ∷ (-[1+ 19 ]) ∷ [])
inv1Test-1 = refl

inv1Test-2 : inv1 ((-[1+ 26 ]) ∷ (+ 27) ∷ (-[1+ 19 ]) ∷ (-[1+ 22 ]) ∷ (-[1+ 6 ]) ∷ []) ((+ 0) ∷ (+ 25) ∷ (-[1+ 14 ]) ∷ (-[1+ 5 ]) ∷ (+ 4) ∷ (-[1+ 23 ]) ∷ []) 8 true true ≡ ((-[1+ 32 ]) ∷ (+ 20) ∷ (+ 24) ∷ (-[1+ 10 ]) ∷ (-[1+ 14 ]) ∷ (-[1+ 24 ]) ∷ (-[1+ 22 ]) ∷ (-[1+ 8 ]) ∷ [])
inv1Test-2 = refl

inv1Test-3 : inv1 ((+ 6) ∷ (-[1+ 14 ]) ∷ (-[1+ 29 ]) ∷ (+ 16) ∷ []) ((-[1+ 16 ]) ∷ (-[1+ 3 ]) ∷ (-[1+ 12 ]) ∷ (-[1+ 18 ]) ∷ []) 7 true false ≡ ((+ 11) ∷ (-[1+ 3 ]) ∷ (-[1+ 10 ]) ∷ (-[1+ 29 ]) ∷ (-[1+ 21 ]) ∷ (-[1+ 17 ]) ∷ (+ 25) ∷ [])
inv1Test-3 = refl

inv1Test-4 : inv1 ((+ 28) ∷ (+ 25) ∷ (+ 19) ∷ (-[1+ 5 ]) ∷ (-[1+ 19 ]) ∷ []) ((+ 18) ∷ (+ 21) ∷ (-[1+ 25 ]) ∷ (-[1+ 21 ]) ∷ (+ 9) ∷ []) 10 false false ≡ ((+ 19) ∷ (+ 35) ∷ (+ 15) ∷ (+ 38) ∷ (+ 20) ∷ (-[1+ 12 ]) ∷ (+ 6) ∷ (-[1+ 27 ]) ∷ (-[1+ 16 ]) ∷ (-[1+ 7 ]) ∷ [])
inv1Test-4 = refl

inv1Test-5 : inv1 ((+ 9) ∷ (-[1+ 1 ]) ∷ (-[1+ 21 ]) ∷ (-[1+ 21 ]) ∷ []) ((-[1+ 29 ]) ∷ (+ 25) ∷ (-[1+ 29 ]) ∷ (-[1+ 16 ]) ∷ (+ 19) ∷ []) 7 true true ≡ ((+ 10) ∷ (+ 29) ∷ (-[1+ 0 ]) ∷ (-[1+ 35 ]) ∷ (-[1+ 9 ]) ∷ (-[1+ 33 ]) ∷ (-[1+ 22 ]) ∷ [])
inv1Test-5 = refl

reconTest-0 : reconstruct 2 9 7 (side false false false false) ((((-[1+ 6 ]) ∷ (-[1+ 9 ]) ∷ (-[1+ 9 ]) ∷ []) ∷ ((-[1+ 1 ]) ∷ (+ 0) ∷ (-[1+ 7 ]) ∷ []) ∷ []) ∷ (((+ 14) ∷ (+ 20) ∷ []) ∷ ((-[1+ 6 ]) ∷ (-[1+ 8 ]) ∷ []) ∷ []) ∷ (((-[1+ 7 ]) ∷ (+ 4) ∷ (-[1+ 0 ]) ∷ []) ∷ ((-[1+ 18 ]) ∷ (+ 3) ∷ (+ 6) ∷ []) ∷ []) ∷ (((-[1+ 9 ]) ∷ (-[1+ 10 ]) ∷ []) ∷ ((-[1+ 3 ]) ∷ (-[1+ 15 ]) ∷ []) ∷ []) ∷ (((+ 1) ∷ (-[1+ 0 ]) ∷ (+ 18) ∷ (+ 17) ∷ []) ∷ ((-[1+ 19 ]) ∷ (+ 18) ∷ (+ 1) ∷ (-[1+ 15 ]) ∷ []) ∷ ((-[1+ 0 ]) ∷ (+ 2) ∷ (-[1+ 0 ]) ∷ (+ 10) ∷ []) ∷ ((+ 0) ∷ (-[1+ 8 ]) ∷ (+ 10) ∷ (+ 10) ∷ []) ∷ []) ∷ (((-[1+ 8 ]) ∷ (-[1+ 16 ]) ∷ (-[1+ 3 ]) ∷ (-[1+ 18 ]) ∷ (+ 2) ∷ []) ∷ ((+ 5) ∷ (-[1+ 18 ]) ∷ (+ 15) ∷ (+ 6) ∷ (+ 3) ∷ []) ∷ ((+ 4) ∷ (+ 17) ∷ (-[1+ 19 ]) ∷ (+ 8) ∷ (-[1+ 17 ]) ∷ []) ∷ []) ∷ (((-[1+ 8 ]) ∷ (+ 19) ∷ (-[1+ 7 ]) ∷ (-[1+ 12 ]) ∷ []) ∷ ((-[1+ 4 ]) ∷ (+ 9) ∷ (+ 2) ∷ (+ 12) ∷ []) ∷ ((+ 2) ∷ (+ 13) ∷ (-[1+ 3 ]) ∷ (+ 9) ∷ []) ∷ []) ∷ []) ≡ (((-[1+ 11 ]) ∷ (+ 5) ∷ (+ 10) ∷ (-[1+ 17 ]) ∷ (-[1+ 24 ]) ∷ (+ 9) ∷ (+ 0) ∷ (+ 6) ∷ (-[1+ 34 ]) ∷ []) ∷ ((-[1+ 9 ]) ∷ (-[1+ 26 ]) ∷ (-[1+ 13 ]) ∷ (-[1+ 0 ]) ∷ (-[1+ 23 ]) ∷ (-[1+ 15 ]) ∷ (-[1+ 14 ]) ∷ (-[1+ 22 ]) ∷ (-[1+ 11 ]) ∷ []) ∷ ((+ 2) ∷ (-[1+ 14 ]) ∷ (+ 2) ∷ (+ 7) ∷ (-[1+ 8 ]) ∷ (-[1+ 2 ]) ∷ (-[1+ 0 ]) ∷ (-[1+ 18 ]) ∷ (-[1+ 4 ]) ∷ []) ∷ ((+ 9) ∷ (-[1+ 18 ]) ∷ (-[1+ 18 ]) ∷ (+ 7) ∷ (+ 8) ∷ (+ 5) ∷ (-[1+ 3 ]) ∷ (-[1+ 0 ]) ∷ (-[1+ 9 ]) ∷ []) ∷ ((+ 3) ∷ (+ 1) ∷ (+ 1) ∷ (-[1+ 1 ]) ∷ (+ 2) ∷ (-[1+ 4 ]) ∷ (-[1+ 10 ]) ∷ (-[1+ 4 ]) ∷ (-[1+ 7 ]) ∷ []) ∷ ((-[1+ 1 ]) ∷ (+ 3) ∷ (+ 6) ∷ (+ 0) ∷ (-[1+ 11 ]) ∷ (-[1+ 8 ]) ∷ (-[1+ 8 ]) ∷ (-[1+ 1 ]) ∷ (-[1+ 21 ]) ∷ []) ∷ ((-[1+ 12 ]) ∷ (-[1+ 14 ]) ∷ (-[1+ 14 ]) ∷ (-[1+ 12 ]) ∷ (+ 19) ∷ (+ 11) ∷ (-[1+ 20 ]) ∷ (+ 0) ∷ (+ 11) ∷ []) ∷ [])
reconTest-0 = refl

reconTest-1 : reconstruct 2 9 7 (side true true true true) ((((-[1+ 13 ]) ∷ (+ 17) ∷ (+ 3) ∷ []) ∷ ((-[1+ 1 ]) ∷ (-[1+ 17 ]) ∷ (+ 7) ∷ []) ∷ ((-[1+ 14 ]) ∷ (-[1+ 6 ]) ∷ (+ 1) ∷ []) ∷ []) ∷ (((+ 12) ∷ (+ 19) ∷ (+ 3) ∷ (-[1+ 10 ]) ∷ []) ∷ ((+ 1) ∷ (-[1+ 2 ]) ∷ (+ 14) ∷ (-[1+ 14 ]) ∷ []) ∷ ((-[1+ 0 ]) ∷ (+ 0) ∷ (-[1+ 0 ]) ∷ (-[1+ 8 ]) ∷ []) ∷ []) ∷ (((-[1+ 14 ]) ∷ (+ 20) ∷ (-[1+ 10 ]) ∷ []) ∷ ((-[1+ 0 ]) ∷ (+ 10) ∷ (-[1+ 9 ]) ∷ []) ∷ ((-[1+ 16 ]) ∷ (-[1+ 14 ]) ∷ (+ 18) ∷ []) ∷ ((+ 14) ∷ (+ 5) ∷ (-[1+ 17 ]) ∷ []) ∷ []) ∷ (((-[1+ 4 ]) ∷ (+ 18) ∷ (+ 2) ∷ (-[1+ 3 ]) ∷ []) ∷ ((+ 9) ∷ (+ 6) ∷ (-[1+ 10 ]) ∷ (-[1+ 16 ]) ∷ []) ∷ ((+ 20) ∷ (-[1+ 17 ]) ∷ (+ 11) ∷ (+ 1) ∷ []) ∷ ((-[1+ 6 ]) ∷ (-[1+ 11 ]) ∷ (+ 16) ∷ (-[1+ 11 ]) ∷ []) ∷ []) ∷ (((+ 20) ∷ (+ 6) ∷ (-[1+ 13 ]) ∷ (-[1+ 9 ]) ∷ (+ 7) ∷ (+ 3) ∷ []) ∷ ((-[1+ 10 ]) ∷ (-[1+ 16 ]) ∷ (+ 6) ∷ (-[1+ 1 ]) ∷ (-[1+ 10 ]) ∷ (+ 9) ∷ []) ∷ ((+ 19) ∷ (-[1+ 9 ]) ∷ (+ 13) ∷ (+ 9) ∷ (+ 11) ∷ (+ 0) ∷ []) ∷ ((+ 10) ∷ (-[1+ 2 ]) ∷ (-[1+ 1 ]) ∷ (+ 10) ∷ (+ 5) ∷ (-[1+ 10 ]) ∷ []) ∷ ((-[1+ 12 ]) ∷ (+ 4) ∷ (+ 14) ∷ (-[1+ 8 ]) ∷ (+ 20) ∷ (+ 11) ∷ []) ∷ []) ∷ (((+ 1) ∷ (-[1+ 8 ]) ∷ (-[1+ 14 ]) ∷ (+ 11) ∷ (-[1+ 2 ]) ∷ []) ∷ ((+ 12) ∷ (+ 15) ∷ (+ 12) ∷ (+ 3) ∷ (-[1+ 15 ]) ∷ []) ∷ ((+ 2) ∷ (+ 17) ∷ (-[1+ 17 ]) ∷ (-[1+ 0 ]) ∷ (+ 3) ∷ []) ∷ ((+ 15) ∷ (-[1+ 2 ]) ∷ (+ 11) ∷ (-[1+ 3 ]) ∷ (-[1+ 1 ]) ∷ []) ∷ ((+ 1) ∷ (-[1+ 8 ]) ∷ (+ 17) ∷ (-[1+ 19 ]) ∷ (+ 10) ∷ []) ∷ []) ∷ (((+ 15) ∷ (-[1+ 3 ]) ∷ (+ 0) ∷ (-[1+ 2 ]) ∷ (+ 9) ∷ (-[1+ 1 ]) ∷ []) ∷ ((+ 12) ∷ (+ 2) ∷ (+ 2) ∷ (-[1+ 2 ]) ∷ (+ 2) ∷ (+ 6) ∷ []) ∷ ((+ 2) ∷ (-[1+ 8 ]) ∷ (+ 8) ∷ (+ 3) ∷ (+ 1) ∷ (+ 13) ∷ []) ∷ ((-[1+ 10 ]) ∷ (+ 13) ∷ (-[1+ 9 ]) ∷ (-[1+ 7 ]) ∷ (+ 3) ∷ (+ 10) ∷ []) ∷ ((-[1+ 1 ]) ∷ (-[1+ 14 ]) ∷ (+ 6) ∷ (-[1+ 9 ]) ∷ (+ 19) ∷ (+ 17) ∷ []) ∷ []) ∷ []) ≡ (((-[1+ 24 ]) ∷ (-[1+ 1 ]) ∷ (+ 7) ∷ (-[1+ 5 ]) ∷ (+ 10) ∷ (+ 1) ∷ (+ 10) ∷ (+ 15) ∷ (+ 11) ∷ []) ∷ ((-[1+ 7 ]) ∷ (+ 3) ∷ (+ 19) ∷ (+ 15) ∷ (+ 18) ∷ (+ 5) ∷ (+ 10) ∷ (-[1+ 0 ]) ∷ (-[1+ 8 ]) ∷ []) ∷ ((-[1+ 6 ]) ∷ (-[1+ 17 ]) ∷ (+ 3) ∷ (+ 7) ∷ (+ 3) ∷ (+ 2) ∷ (+ 5) ∷ (-[1+ 4 ]) ∷ (+ 8) ∷ []) ∷ ((-[1+ 0 ]) ∷ (-[1+ 17 ]) ∷ (+ 12) ∷ (+ 6) ∷ (-[1+ 32 ]) ∷ (-[1+ 8 ]) ∷ (+ 1) ∷ (+ 2) ∷ (+ 4) ∷ []) ∷ ((-[1+ 2 ]) ∷ (-[1+ 18 ]) ∷ (-[1+ 12 ]) ∷ (-[1+ 5 ]) ∷ (-[1+ 25 ]) ∷ (-[1+ 0 ]) ∷ (+ 2) ∷ (+ 12) ∷ (+ 2) ∷ []) ∷ ((-[1+ 2 ]) ∷ (-[1+ 9 ]) ∷ (-[1+ 28 ]) ∷ (-[1+ 26 ]) ∷ (-[1+ 15 ]) ∷ (-[1+ 1 ]) ∷ (+ 4) ∷ (+ 13) ∷ (+ 6) ∷ []) ∷ ((-[1+ 30 ]) ∷ (-[1+ 36 ]) ∷ (-[1+ 35 ]) ∷ (-[1+ 37 ]) ∷ (-[1+ 35 ]) ∷ (+ 2) ∷ (+ 13) ∷ (+ 16) ∷ (+ 21) ∷ []) ∷ [])
reconTest-1 = refl

-- The forward step for a whole line with no neighbours, to state what
-- `inv1` inverts: with x the samples and the mirror x[n] = x[n−2],
--   h[i] = x[2i+1] − ((x[2i] + x[2i+2]) >> 1)
--   l[i] = x[2i]   + ((h[i−1] + h[i] + 2) >> 2)     (h[−1] = h[0], h past the end = last h)
-- (An encoder is not needed to decode; this is for checking.)
fwdHigh : List ℤ → List ℤ
fwdHigh x = map hi (range (half (length x)))
  where
    xs : ℕ → ℤ
    xs i = if (length x ∸ 1) <ᵇ i then indexᶻ x (length x ∸ 2) else indexᶻ x i
    hi : ℕ → ℤ
    hi i = indexᶻ x (suc (2 * i)) -ᶻ asr (xs (2 * i) +ᶻ xs (2 * i + 2)) 1

fwdLow : List ℤ → List ℤ
fwdLow x = map lo (range (ceilHalf (length x)))
  where
    hs : List ℤ
    hs = fwdHigh x
    h : ℕ → ℤ         -- h[i−1] as hh i
    h j = indexClamp hs (j ∸ 1)
    lo : ℕ → ℤ
    lo i = indexᶻ x (2 * i) +ᶻ asr (h i +ᶻ h (suc i) +ᶻ + 2) 2

-- Round trips, no neighbours: 2 to 9 samples.
roundTrip : List ℤ → Bool
roundTrip x = eqList (inv1 (fwdLow x) (fwdHigh x) (length x) false false) x
  where
    eqList : List ℤ → List ℤ → Bool
    eqList []       []       = true
    eqList (a ∷ as) (b ∷ bs) = (a ≡ᶻ b) ∧ eqList as bs
    eqList _        _        = false

private
  s₂ s₃ s₅ s₈ s₉ : List ℤ
  s₂ = + 7 ∷ -[1+ 2 ] ∷ []
  s₃ = + 5 ∷ + 100 ∷ -[1+ 40 ] ∷ []
  s₅ = + 1 ∷ + 2 ∷ + 4 ∷ + 8 ∷ + 16 ∷ []
  s₈ = + 9 ∷ -[1+ 5 ] ∷ + 0 ∷ + 33 ∷ + 31 ∷ -[1+ 70 ] ∷ + 2 ∷ + 2 ∷ []
  s₉ = + 100 ∷ + 90 ∷ + 80 ∷ + 70 ∷ + 60 ∷ + 70 ∷ + 80 ∷ + 90 ∷ + 100 ∷ []

roundTrip-examples : (roundTrip s₂ ≡ true) × (roundTrip s₃ ≡ true) × (roundTrip s₅ ≡ true) × (roundTrip s₈ ≡ true) × (roundTrip s₉ ≡ true)
roundTrip-examples = refl , refl , refl , refl , refl

------------------------------------------------------------------------
-- 2  The file: boxes, the track of the sensor data, the image header.
--
-- A CR3 file is an ISO base media file (brand `crx `, first box `ftyp`).
-- Boxes: a 4-byte big-endian size (counting the 8-byte header), a 4-byte
-- type; size 1 means a 64-bit size follows the type (header 16 bytes),
-- size 0 means "to the end of the file" (top level only). All numbers in
-- boxes and in the image headers below are BIG-endian unless said otherwise.
--
-- What to find (box path from the file start; a box not listed is skipped):
--   moov / trak            one per track; the file has several:
--                          the camera's JPEGs (full size and 1620 × 1080),
--                          the sensor data (RAW; possibly twice for a dual
--                          pixel file), and the timed metadata (CTMD)
--   trak / mdia / minf / stbl / stsd
--                          a "full box": 4 bytes version+flags, 4 bytes
--                          entry count, then the sample entry.
--       The sample entry of the sensor data (and of the JPEG tracks)
--       has the type `CRAW`; its own header is 8 bytes, followed by 82
--       bytes of fixed fields (the common video sample entry), after
--       which its child boxes begin:
--         CMP1   the image header of §2.1 (present for sensor data)
--         CDI1   areas of the sensor (§9.3)
--         JPEG   (marks a JPEG track: not the sensor data)
--       The sample entry of the metadata track has the type `CTMD`.
--   trak / mdia / minf / stbl / stsz, stsc, co64   (full boxes)
--       stsz: version+flags (4), sample size (4; 0 means "a table follows"),
--             sample count (4), then, if the size was 0, one 4-byte size per sample.
--       co64: version+flags (4), count (4), then 8-byte chunk offsets.
--       For a still image there is one sample in one chunk: the sample
--       starts at the first chunk offset, from the start of the file, and
--       is as long as the first sample size.
--
-- The sensor data is the track whose CMP1 parses (§2.1) and whose
-- bitDepth × mosaicWidth × mosaicHeight is the largest; with a tie
-- (dual pixel files hold the sensor data twice) the first one in the file.
-- Only the first sample of that track is read.

record BoxHeader : Set where
  constructor boxHeader
  field
    boxSize   : ℕ        -- 0 = to the end of the file
    boxType   : List ℕ   -- 4 bytes
    boxHdrLen : ℕ        -- 8 or 16
open BoxHeader

be16 : List ℕ → ℕ → ℕ
be16 bs o = indexℕ bs o * 256 + indexℕ bs (suc o)

be32 : List ℕ → ℕ → ℕ
be32 bs o = be16 bs o * 65536 + be16 bs (o + 2)

be64 : List ℕ → ℕ → ℕ
be64 bs o = be32 bs o * 4294967296 + be32 bs (o + 4)

le16 : List ℕ → ℕ → ℕ
le16 bs o = indexℕ bs o + indexℕ bs (suc o) * 256

le32 : List ℕ → ℕ → ℕ
le32 bs o = le16 bs o + le16 bs (o + 2) * 65536

-- the number a signed 32-bit field holds
int32 : ℕ → ℤ
int32 v = if v <ᵇ 2147483648 then + v else -[1+ (4294967295 ∸ v) ]

parseBoxHeader : List ℕ → Maybe BoxHeader
parseBoxHeader bs =
  if length bs <ᵇ 8 then nothing
  else (if be32 bs 0 ≡ᵇ 1
        then (if length bs <ᵇ 16 then nothing else just (boxHeader (be64 bs 8) (take 4 (drop 4 bs)) 16))
        else just (boxHeader (be32 bs 0) (take 4 (drop 4 bs)) 8))

-- The first box of an EOS R file: size 24, type "ftyp", major brand "crx ".
private
  ftypBytes : List ℕ
  ftypBytes = 0 ∷ 0 ∷ 0 ∷ 24 ∷ 102 ∷ 116 ∷ 121 ∷ 112 ∷ 99 ∷ 114 ∷ 120 ∷ 32 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 99 ∷ 114 ∷ 120 ∷ 32 ∷ 105 ∷ 115 ∷ 111 ∷ 109 ∷ []

ftyp-example : parseBoxHeader ftypBytes ≡ just (boxHeader 24 (102 ∷ 116 ∷ 121 ∷ 112 ∷ []) 8)
ftyp-example = refl

----------------------------------------------------------------------
-- 2.1  The image header (the content of the CMP1 box).
--
--   offset  size  meaning
--     0      2    0xFF00 (marker)
--     2      2    0x0030 (length of what follows: the box content is 52 bytes)
--     4      2    version: 0x0100 or 0x0200 (0x0200 = tiles may carry a
--                 quantization map and subbands carry new-style headers, §3)
--     6      2    0
--     8      4    mosaic width  (pixels of the sensor array, including the dark borders)
--    12      4    mosaic height
--    16      4    tile width  (mosaic units; halve for plane units)
--    20      4    tile height
--    24      1    bit depth of a sample (14 in every sample seen)
--    25      1    high nibble: number of planes (4);  low nibble: color layout (§9.1)
--    26      1    high nibble: coding type (0 = the type of this specification);
--                 low nibble: number of wavelet levels, 0..3
--    27      1    bit 7: tiles in columns, bit 6: tiles in rows (informative; the grid follows from the sizes)
--    28      4    size in bytes of the header that opens the sample (§3)
--    32     20    not used here
-- Longer headers exist (up to 85 bytes); the extra bytes matter only to
-- coding types this specification does not cover.
--
-- The levels: 0 means lossless without wavelets (each plane is one
-- subband); 1..3 means wavelet coding, which is lossy (the quantization
-- of §7 loses information). Sample files: "RAW" = 0 levels on most
-- bodies; "CRAW" = 3 levels.

record Image : Set where
  constructor image
  field
    version   : ℕ
    mosaicW mosaicH : ℕ
    tileW tileH : ℕ     -- in mosaic units
    bitDepth  : ℕ
    layout    : ℕ       -- 0..3
    levels    : ℕ       -- 0..3
    hdrBytes  : ℕ       -- size of the sample header
open Image

-- Refusals at this stage (each makes the whole file unsupported):
--   · fewer than 40 bytes of header; version not 0x100 / 0x200; header size 0;
--   · coding type not 0 (types 1 and 3 exist for other camera families, UNVERIFIED);
--   · number of planes not 4 (one plane exists with 8-bit data only);
--   · bit depth not in 9..14;
--   · odd mosaic or tile sizes; layout > 3; levels > 3;
--   · a tile larger than the mosaic; plane size (half the mosaic) over 32767;
--   · a tile width or height below 22 plane units, including the last
--     column/row of tiles (the remainder); more than 255 tile columns or rows.
validCmp1 : List ℕ → Bool
validCmp1 b =
    not (length b <ᵇ 40)
  ∧ ((be16 b 4 ≡ᵇ 256) ∨ (be16 b 4 ≡ᵇ 512))
  ∧ not (be32 b 28 ≡ᵇ 0)
  ∧ (shrℕ (indexℕ b 26) 4 ≡ᵇ 0)
  ∧ (shrℕ (indexℕ b 25) 4 ≡ᵇ 4)
  ∧ not ((indexℕ b 24 <ᵇ 9) ∨ (14 <ᵇ indexℕ b 24))
  ∧ not (odd (be32 b 8) ∨ odd (be32 b 12) ∨ odd (be32 b 16) ∨ odd (be32 b 20))
  ∧ not (3 <ᵇ modℕ (indexℕ b 25) 16)
  ∧ not (3 <ᵇ modℕ (indexℕ b 26) 16)
  ∧ not ((be32 b 8 <ᵇ be32 b 16) ∨ (be32 b 12 <ᵇ be32 b 20))
  ∧ not ((65534 <ᵇ be32 b 8) ∨ (65534 <ᵇ be32 b 12))
  ∧ not ((half (be32 b 16) <ᵇ 22) ∨ (half (be32 b 20) <ᵇ 22))
  ∧ not ((lastTile (half (be32 b 8)) (half (be32 b 16)) <ᵇ 22) ∨ (lastTile (half (be32 b 12)) (half (be32 b 20)) <ᵇ 22))
  ∧ not ((255 <ᵇ tileCount (half (be32 b 8)) (half (be32 b 16))) ∨ (255 <ᵇ tileCount (half (be32 b 12)) (half (be32 b 20))))
  where
    -- size of the last tile of a row or column
    lastTile : ℕ → ℕ → ℕ
    lastTile size tile = size ∸ (tile * (tileCount size tile ∸ 1))

parseCmp1 : List ℕ → Maybe Image
parseCmp1 b =
  if validCmp1 b
  then just (image (be16 b 4) (be32 b 8) (be32 b 12) (be32 b 16) (be32 b 20)
                   (indexℕ b 24) (modℕ (indexℕ b 25) 16) (modℕ (indexℕ b 26) 16) (be32 b 28))
  else nothing

-- The CMP1 content of the EOS R sample in this repository: 6888 × 4546
-- mosaic, tiles 3444 wide (two columns), 14 bits, layout 0, no wavelet, header of 216 bytes.
private
  cmp1EosR : List ℕ
  cmp1EosR = 255 ∷ 0 ∷ 0 ∷ 48 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 26 ∷ 232 ∷ 0 ∷ 0 ∷ 17 ∷ 194 ∷ 0 ∷ 0 ∷ 13 ∷ 116 ∷ 0 ∷ 0 ∷ 17 ∷ 194
           ∷ 14 ∷ 64 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 216 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷ 1 ∷ 1 ∷ 0 ∷ 0 ∷ []

cmp1-example : parseCmp1 cmp1EosR ≡ just (image 256 6888 4546 3444 4546 14 0 0 216)
cmp1-example = refl

-- Plane and tile geometry derived from the header (all in plane units).
planeW planeH tilePW tilePH tileCols tileRows : Image → ℕ
planeW  i = half (mosaicW i)
planeH  i = half (mosaicH i)
tilePW  i = half (tileW i)
tilePH  i = half (tileH i)
tileCols i = tileCount (planeW i) (tilePW i)
tileRows i = tileCount (planeH i) (tilePH i)

geometry-example : (planeW (image 256 6888 4546 3444 4546 14 0 0 216) ≡ 3444) × (tilePW (image 256 6888 4546 3444 4546 14 0 0 216) ≡ 1722)
                 × (tileCols (image 256 6888 4546 3444 4546 14 0 0 216) ≡ 2) × (tileRows (image 256 6888 4546 3444 4546 14 0 0 216) ≡ 1)
geometry-example = refl , refl , refl , refl

------------------------------------------------------------------------
-- 3  The sample: header, then the data.
--
-- The sample (the bytes of the track's first sample) begins with a header
-- of `hdrBytes` bytes, then the data of all tiles. The header holds, for
-- each tile in order, a tile header, then for each of the 4 planes a
-- plane header, then for each of the 3·L+1 subbands a subband header:
--
--   tile header     sign  size  (tile size) …   (below)
--   plane header    …
--   subband header  …
--
-- Tile header: u16 0xFF01 (size 8) or 0xFF11 (size 8 or 16); u16 size;
--   u32 tileSize (the bytes of this tile's data); u16 tile number
--   (must be the running number); u16 tail: 0 when size = 8, 0x4000 when
--   size = 16; with size 16 also u32 qpBytes (the bytes of the
--   quantization map at the start of the tile's data), u16 extraBytes
--   (bytes after the map that are skipped), u16 0.
--   The header occupies size + 4 bytes.
-- Plane header (12 bytes): u16 0xFF02 or 0xFF12; u16 8; u32 planeSize
--   (bytes of the plane's data); u8: high nibble = plane number (running),
--   bit 3 = "predicted" flag (subband 0 uses the predicted line code), bits 1..2 =
--   rounding bits (nonzero: UNVERIFIED, refused); 3 bytes 0.
-- Subband header: u16 0xFF03 (size 8) or 0xFF13 (size 16); u16 size; u32
--   subbandSize (bytes, padding included); then
--   old style (0xFF03): u32 w = bits 31..28 subband number (running), bit 27 =
--     adaptive-index flag, bits 26..19 = quantization index start value
--     q, bits 18..0 = number of padding bytes at the end of the subband;
--   new style (0xFF13): u16 whose top nibble = subband number and the other
--     12 bits 0; u16 qMult; u32 qBase (signed); u16 padding bytes; u16 0.
--   The header occupies size + 4 bytes. The subband's bits are its
--   `subbandSize − padding` first bytes.

record SubbandHdr : Set where
  constructor subbandHdr
  field
    sbSize     : ℕ    -- bytes of the subband including padding
    sbData     : ℕ    -- bytes of bit data
    sbAdaptive : Bool
    sbQ        : ℕ
    sbQBase    : ℤ
    sbQMult    : ℕ
open SubbandHdr

record PlaneHdr : Set where
  constructor planeHdr
  field
    plSize      : ℕ
    plPredicted : Bool
    plSubbands  : List SubbandHdr
open PlaneHdr

record TileHdr : Set where
  constructor tileHdr
  field
    tlSize     : ℕ
    tlQpBytes  : ℕ
    tlExtra    : ℕ
    tlPlanes   : List PlaneHdr
open TileHdr

parseSubband : ℕ → List ℕ → Maybe (SubbandHdr × List ℕ)
parseSubband n b =
  if not (shrℕ (indexℕ b 8) 4 ≡ᵇ n) then nothing
  else (if (be16 b 0 ≡ᵇ 65283) ∧ (be16 b 2 ≡ᵇ 8)
        then (let w = be32 b 8 ; pad = modℕ w 524288
              in if be32 b 4 <ᵇ pad then nothing
                 else just (subbandHdr (be32 b 4) (be32 b 4 ∸ pad) (odd (shrℕ w 27)) (modℕ (shrℕ w 19) 256) (+ 0) 0 , drop 12 b))
        else (if (be16 b 0 ≡ᵇ 65299) ∧ (be16 b 2 ≡ᵇ 16)
              then (if (not (modℕ (be16 b 8) 4096 ≡ᵇ 0)) ∨ (not (be16 b 18 ≡ᵇ 0)) ∨ (be32 b 4 <ᵇ be16 b 16) then nothing
                    else just (subbandHdr (be32 b 4) (be32 b 4 ∸ be16 b 16) false 0 (int32 (be32 b 12)) (be16 b 10) , drop 20 b))
              else nothing))

parseSubbands : ℕ → ℕ → List ℕ → Maybe (List SubbandHdr × List ℕ)
parseSubbands zero    _ b = just ([] , b)
parseSubbands (suc k) n b =
  parseSubband n b >>= λ { (h , r) → parseSubbands k (suc n) r >>= λ { (hs , r′) → just (h ∷ hs , r′) } }

-- `subbands` = 3·levels + 1
parsePlane : ℕ → ℕ → List ℕ → Maybe (PlaneHdr × List ℕ)
parsePlane subbands n b =
  if not (((be16 b 0 ≡ᵇ 65282) ∨ (be16 b 0 ≡ᵇ 65298)) ∧ (be16 b 2 ≡ᵇ 8)) then nothing
  else (if not (shrℕ (indexℕ b 8) 4 ≡ᵇ n) then nothing
  else (if not (modℕ (indexℕ b 9 * 65536 + be16 b 10) 16777216 ≡ᵇ 0) then nothing
  else (if not (modℕ (shrℕ (indexℕ b 8) 1) 4 ≡ᵇ 0) then nothing      -- rounding bits: refused
  else parseSubbands subbands 0 (drop 12 b) >>= λ { (hs , r) →
         just (planeHdr (be32 b 4) (odd (shrℕ (indexℕ b 8) 3)) hs , r) })))

parsePlanes : ℕ → ℕ → ℕ → List ℕ → Maybe (List PlaneHdr × List ℕ)
parsePlanes zero    _ _ b = just ([] , b)
parsePlanes (suc k) subbands n b =
  parsePlane subbands n b >>= λ { (h , r) → parsePlanes k subbands (suc n) r >>= λ { (hs , r′) → just (h ∷ hs , r′) } }

parseTile : ℕ → ℕ → List ℕ → Maybe (TileHdr × List ℕ)
parseTile number subbands b =
  let sign = be16 b 0 ; sz = be16 b 2 in
  if not (((sign ≡ᵇ 65281) ∧ (sz ≡ᵇ 8)) ∨ ((sign ≡ᵇ 65297) ∧ ((sz ≡ᵇ 8) ∨ (sz ≡ᵇ 16)))) then nothing
  else (if not (be16 b 8 ≡ᵇ number) then nothing
  else (if not (be16 b 10 ≡ᵇ (if sz ≡ᵇ 16 then 16384 else 0)) then nothing
  else (if (sz ≡ᵇ 16) ∧ (not (be16 b 18 ≡ᵇ 0)) then nothing
  else parsePlanes 4 subbands 0 (drop (sz + 4) b) >>= λ { (ps , r) →
         just (tileHdr (be32 b 4) (if sz ≡ᵇ 16 then be32 b 12 else 0) (if sz ≡ᵇ 16 then be16 b 16 else 0) ps , r) })))

parseTiles : ℕ → ℕ → ℕ → List ℕ → Maybe (List TileHdr)
parseTiles zero    _ _ _ = just []
parseTiles (suc k) number subbands b =
  parseTile number subbands b >>= λ { (t , r) → parseTiles k (suc number) subbands r >>= λ ts → just (t ∷ ts) }

-- The header of the sample: the tile count comes from the image header.
parseSampleHeader : Image → List ℕ → Maybe (List TileHdr)
parseSampleHeader i b =
  if length b <ᵇ hdrBytes i then nothing
  else parseTiles (tileCols i * tileRows i) 0 (suc (3 * levels i)) (take (hdrBytes i) b)

-- Where the bits are, from the start of the data (the byte after the sample header):
--   tile t starts at the sum of the sizes of the tiles before it;
--   inside it, the quantization map starts there (qpBytes), the plane data
--   starts after qpBytes + extraBytes, plane p at the sum of the sizes of the planes before it;
--   inside a plane, subband s at the sum of the (padded) sizes of the subbands before it.
sumSizes : List ℕ → ℕ
sumSizes []       = 0
sumSizes (x ∷ xs) = x + sumSizes xs

-- The two-tile EOS R sample header (216 bytes, levels 0): tile 0 is
-- 13667616 bytes, its first plane 3245888, the subband holds 3245884 bytes
-- of data and 4 of padding; the quantization index start value is 4 and
-- the "predicted" flag is set.
private
  hdrEosR : List ℕ
  hdrEosR =
    255 ∷ 1 ∷ 0 ∷ 8 ∷ 0 ∷ 208 ∷ 141 ∷ 32 ∷ 0 ∷ 0 ∷ 0 ∷ 0
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 49 ∷ 135 ∷ 64 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 49 ∷ 135 ∷ 64 ∷ 0 ∷ 32 ∷ 0 ∷ 4
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 39 ∷ 192 ∷ 24 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 39 ∷ 192 ∷ 0 ∷ 32 ∷ 0 ∷ 0
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 33 ∷ 16 ∷ 40 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 33 ∷ 16 ∷ 0 ∷ 32 ∷ 0 ∷ 5
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 50 ∷ 189 ∷ 16 ∷ 56 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 50 ∷ 189 ∷ 16 ∷ 0 ∷ 32 ∷ 0 ∷ 7
    ∷ 255 ∷ 1 ∷ 0 ∷ 8 ∷ 0 ∷ 222 ∷ 36 ∷ 152 ∷ 0 ∷ 1 ∷ 0 ∷ 0
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 53 ∷ 41 ∷ 128 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 53 ∷ 41 ∷ 128 ∷ 0 ∷ 32 ∷ 0 ∷ 6
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 57 ∷ 17 ∷ 40 ∷ 24 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 57 ∷ 17 ∷ 40 ∷ 0 ∷ 32 ∷ 0 ∷ 5
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 57 ∷ 14 ∷ 40 ∷ 40 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 57 ∷ 14 ∷ 40 ∷ 0 ∷ 32 ∷ 0 ∷ 5
    ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 219 ∷ 200 ∷ 56 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 54 ∷ 219 ∷ 200 ∷ 0 ∷ 32 ∷ 0 ∷ 4 ∷ []

sampleHeader-example :
  (parseSampleHeader (image 256 6888 4546 3444 4546 14 0 0 216) hdrEosR ≡
    just ( tileHdr 13667616 0 0
             ( planeHdr 3245888 true (subbandHdr 3245888 3245884 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3549120 true (subbandHdr 3549120 3549120 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3547408 true (subbandHdr 3547408 3547403 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3325200 true (subbandHdr 3325200 3325193 false 4 (+ 0) 0 ∷ []) ∷ [])
         ∷ tileHdr 14558360 0 0
             ( planeHdr 3484032 true (subbandHdr 3484032 3484026 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3739944 true (subbandHdr 3739944 3739939 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3739176 true (subbandHdr 3739176 3739171 false 4 (+ 0) 0 ∷ [])
             ∷ planeHdr 3595208 true (subbandHdr 3595208 3595204 false 4 (+ 0) 0 ∷ []) ∷ [])
         ∷ [] ))
sampleHeader-example = refl

------------------------------------------------------------------------
-- 3.1  Decoding one tile of one plane: the whole chain.
--
-- Input: the image header, the tile's number (column c, row r), its
-- header, the plane number, and `tileBytes`, the sample's data bytes from
-- the start of this tile on. Output: the tile-plane's w × h array of
-- signed coefficient-domain values ("deltas from the mid level").

bandLevel : ℕ → ℕ
bandLevel zero    = 0
bandLevel (suc b) = divℕ b 3

nthL : {A : Set} → A → List A → ℕ → A
nthL d []       _       = d
nthL d (x ∷ _)  zero    = x
nthL d (_ ∷ xs) (suc i) = nthL d xs i

-- One subband: from its bits to a w × h array of coefficients.
--   `tables`: the step tables of the tile when it has a quantization map.
decodeSubband : ℕ → ℕ → Bool → SubbandHdr → Box → Maybe (List (List (List ℕ))) → Bits → Maybe (List (List ℤ))
decodeSubband levels b predFlag hdr bx tables bits =
  if sbData hdr ≡ᵇ 0 then just (replicate (bh bx) (replicate (bw bx) (+ 0)))
  else decodeRows (if (b ≡ᵇ 0) ∧ predFlag then predicted else plain)
                  (sbAdaptive hdr ∧ isNothing tables) (bw bx) (bh bx) (startBand bits (+ sbQ hdr))
       >>= λ rows → scale rows
  where
    isNothing : {A : Set} → Maybe A → Bool
    isNothing nothing  = true
    isNothing (just _) = false
    lvl = bandLevel b
    mapRows : List (List ℕ) → ℕ → List (ℤ × List ℤ) → List (List ℤ)
    mapRows _   _ []                     = []
    mapRows tab r ((q , line) ∷ rest) =
      dequantMap (sbQBase hdr) (sbQMult hdr) (nthL [] tab (tableRow r (bh bx) (rs bx) (re bx)))
                 (bw bx) (cs bx) (ce bx) (3 ∸ levels + lvl) line ∷ mapRows tab (suc r) rest
    oldRows : List (ℤ × List ℤ) → Maybe (List (List ℤ))
    oldRows []                  = just []
    oldRows ((q , line) ∷ rest) =
      oldMultiplier q >>= λ m → oldRows rest >>= λ more → just (dequantOld m line ∷ more)
    -- apply the quantization (nothing at all without wavelets)
    scale : List (ℤ × List ℤ) → Maybe (List (List ℤ))
    scale rows =
      if levels ≡ᵇ 0 then just (map proj₂ rows)
      else maybe (λ ts → just (mapRows (nthL [] ts lvl) 0 rows)) (oldRows rows) tables

-- All subbands of a tile-plane. `start` = offset of subband 0 inside
-- tileBytes.
decodeBands : ℕ → Bool → Maybe (List (List (List ℕ))) → List ℕ → ℕ → ℕ → List SubbandHdr → List Box
            → Maybe (List (List (List ℤ)))
decodeBands levels predFlag tables tileBytes start b []         _          = just []
decodeBands levels predFlag tables tileBytes start b (h ∷ hs)   []         = nothing
decodeBands levels predFlag tables tileBytes start b (h ∷ hs)   (bx ∷ bxs) =
  decodeSubband levels b predFlag h bx tables (bitsOfBytes (take (sbData h) (drop start tileBytes)))
  >>= λ band → decodeBands levels predFlag tables tileBytes (start + sbSize h) (suc b) hs bxs
  >>= λ rest → just (band ∷ rest)

decodeTilePlane : Image → ℕ → ℕ → TileHdr → ℕ → List ℕ → Maybe (List (List ℤ))
decodeTilePlane i c r t p tileBytes =
  let cols = tileCols i ; rows = tileRows i
      w = tileExtent (planeW i) (tilePW i) cols c
      h = tileExtent (planeH i) (tilePH i) rows r
      s = tileSide cols rows c r
      L = levels i
      ph = nthL (planeHdr 0 false []) (tlPlanes t) p
      planeStart = tlQpBytes t + tlExtra t + sumSizes (map plSize (take p (tlPlanes t)))
      tables : Maybe (Maybe (List (List (List ℕ))))
      tables = if (version i ≡ᵇ 512) ∧ not (tlQpBytes t ≡ᵇ 0) ∧ not (L ≡ᵇ 0)
               then (qpGrid w h (bitsOfBytes (take (tlQpBytes t) tileBytes)) >>= λ g → just (just (stepTables L h g)))
               else just nothing
  in tables >>= λ tb →
     decodeBands L (plPredicted ph) tb tileBytes planeStart 0 (plSubbands ph) (subbandBoxes L w h s)
     >>= λ bands → just (reconstruct L w h s bands)

------------------------------------------------------------------------
-- 3.2  Putting tiles together, then the four planes.
--
-- Tile (c, r) of a plane lies at column c·tilePW, row r·tilePH.

joinAcross : List (List (List ℤ)) → List (List ℤ)
joinAcross []             = []
joinAcross (t ∷ [])       = t
joinAcross (t ∷ u ∷ ts)   = zipWith _++_ t (joinAcross (u ∷ ts))

joinDown : List (List (List ℤ)) → List (List ℤ)
joinDown []        = []
joinDown (r ∷ rs)  = r ++ joinDown rs

-- tile rows (each a list of tile-planes, left to right) → plane
assemblePlane : List (List (List (List ℤ))) → List (List ℤ)
assemblePlane tileRows = joinDown (map joinAcross tileRows)

assemble-example :
  assemblePlane (((( + 1 ∷ + 2 ∷ []) ∷ (+ 5 ∷ + 6 ∷ []) ∷ []) ∷ ((+ 3 ∷ []) ∷ (+ 7 ∷ []) ∷ []) ∷ [])
                ∷ (((+ 9 ∷ + 8 ∷ []) ∷ []) ∷ ((+ 4 ∷ []) ∷ []) ∷ []) ∷ [])
  ≡ ((+ 1 ∷ + 2 ∷ + 3 ∷ []) ∷ (+ 5 ∷ + 6 ∷ + 7 ∷ []) ∷ (+ 9 ∷ + 8 ∷ + 4 ∷ []) ∷ [])
assemble-example = refl

-- All tiles of plane p: tile (c, r) has header number r·cols + c and its
-- data starts after the data of the tiles before it.
decodePlane : Image → List TileHdr → List ℕ → ℕ → Maybe (List (List ℤ))
decodePlane i ts dat p = rowsOf rows 0 >>= λ rs → just (assemblePlane rs)
  where
    cols = tileCols i
    rows = tileRows i
    one : ℕ → ℕ → Maybe (List (List ℤ))
    one c r = let n = r * cols + c ; t = nthL (tileHdr 0 0 0 []) ts n
              in decodeTilePlane i c r t p (drop (sumSizes (map tlSize (take n ts))) dat)
    row : ℕ → ℕ → Maybe (List (List (List ℤ)))
    row r zero    = just []
    row r (suc k) = one (cols ∸ suc k) r >>= λ a → row r k >>= λ rest → just (a ∷ rest)
    rowsOf : ℕ → ℕ → Maybe (List (List (List (List ℤ))))
    rowsOf zero    r = just []
    rowsOf (suc f) r = row r cols >>= λ a → rowsOf f (suc r) >>= λ rest → just (a ∷ rest)

------------------------------------------------------------------------
-- 9  From the four planes to the mosaic.
--
-- 9.1  Colors and layout. The four planes are the four color samples of
-- every 2 × 2 cell of the Bayer mosaic: plane 0 = red, 1 = the green that
-- shares a row of the mosaic with red, 2 = the green that shares a row with
-- blue, 3 = blue. The layout number (low nibble of header byte 25) tells
-- where in the cell each one goes (row, column inside the cell):
--
--   layout 0:  R  G₁          layout 1:  G₁ R          (G₁ is in R's row,
--              G₂ B                      B  G₂           G₂ in B's row)
--   layout 2:  G₂ B           layout 3:  B  G₂
--              R  G₁                     G₁ R
--
-- Cell position (dy, dx) of the mosaic sample (2y+dy, 2x+dx) takes
-- plane `planeAt layout dy dx` at (y, x).
-- (Only layout 0 occurs in the main sensor tracks of the sample files;
--  the others occur in the small preview tracks. UNVERIFIED for the main track.)

planeAt : ℕ → ℕ → ℕ → ℕ
planeAt 0 0 0 = 0
planeAt 0 0 1 = 1
planeAt 0 1 0 = 2
planeAt 0 1 1 = 3
planeAt 1 0 0 = 1
planeAt 1 0 1 = 0
planeAt 1 1 0 = 3
planeAt 1 1 1 = 2
planeAt 2 0 0 = 2
planeAt 2 0 1 = 3
planeAt 2 1 0 = 0
planeAt 2 1 1 = 1
planeAt 3 0 0 = 3
planeAt 3 0 1 = 2
planeAt 3 1 0 = 1
planeAt 3 1 1 = 0
planeAt _ _ _ = 0

-- 9.2  Samples. A plane value v (a signed delta) becomes the sample
--   clamp 0 (2^bitDepth − 1) (v + 2^(bitDepth−1)).
-- The clamp matters only for corrupt data and lossy coding.
toSample : ℕ → ℤ → ℕ
toSample depth v = absᶻ (clampᶻ (+ 0) (+ (pow2 depth ∸ 1)) (v +ᶻ (+ pow2 (depth ∸ 1))))

interleave : List ℕ → List ℕ → List ℕ
interleave (a ∷ as) (b ∷ bs) = a ∷ b ∷ interleave as bs
interleave _        _        = []

-- Four planes (in the order of the cell: (0,0), (0,1), (1,0), (1,1)),
-- as rows of samples → the mosaic rows.
mosaicRows : List (List ℕ) → List (List ℕ) → List (List ℕ) → List (List ℕ) → List (List ℕ)
mosaicRows (a ∷ as) (b ∷ bs) (c ∷ cs) (d ∷ ds) = interleave a b ∷ interleave c d ∷ mosaicRows as bs cs ds
mosaicRows _        _        _        _        = []

-- planes: p₀ … p₃ (as decoded, signed), → mosaic of 2·planeH rows × 2·planeW columns.
mosaic : ℕ → ℕ → List (List ℤ) → List (List ℤ) → List (List ℤ) → List (List ℤ) → List (List ℕ)
mosaic layout depth p₀ p₁ p₂ p₃ =
  mosaicRows (pick 0 0) (pick 0 1) (pick 1 0) (pick 1 1)
  where
    byNumber : ℕ → List (List ℤ)
    byNumber 0 = p₀
    byNumber 1 = p₁
    byNumber 2 = p₂
    byNumber _ = p₃
    pick : ℕ → ℕ → List (List ℕ)
    pick dy dx = map (map (toSample depth)) (byNumber (planeAt layout dy dx))

-- Example: 14 bits, layout 0, planes of 2 × 1 samples.
--   plane 0 (red):   [-8192, 0]   → 0, 8192
--   plane 1 (G₁):    [1, 2]
--   plane 2 (G₂):    [3, 4]
--   plane 3 (blue):  [8191, 9000] → 16383 (clamped), 16383
mosaic-example :
  mosaic 0 14 ((-[1+ 8191 ] ∷ + 0 ∷ []) ∷ []) ((+ 1 ∷ + 2 ∷ []) ∷ []) ((+ 3 ∷ + 4 ∷ []) ∷ []) ((+ 8191 ∷ + 9000 ∷ []) ∷ [])
  ≡ ((0 ∷ 8193 ∷ 8192 ∷ 8194 ∷ []) ∷ (8195 ∷ 16383 ∷ 8196 ∷ 16383 ∷ []) ∷ [])
mosaic-example = refl

-- The whole decoder, given the image header and the sample bytes: the
-- mosaic as rows of samples, mosaicH rows of mosaicW samples each.
decodeSensor : Image → List ℕ → Maybe (List (List ℕ))
decodeSensor i sample =
  parseSampleHeader i sample >>= λ ts →
  let dat = drop (hdrBytes i) sample in
  decodePlane i ts dat 0 >>= λ p₀ → decodePlane i ts dat 1 >>= λ p₁ →
  decodePlane i ts dat 2 >>= λ p₂ → decodePlane i ts dat 3 >>= λ p₃ →
  just (mosaic (layout i) (bitDepth i) p₀ p₁ p₂ p₃)


------------------------------------------------------------------------
-- 3.3  Two whole-sample examples (made up for this module: the bit
-- streams are arbitrary bytes, which every valid decoder must turn into
-- some picture; the headers are built by hand and the sizes are below the
-- minimum tile size of real files, which only `parseCmp1` checks). The
-- expected mosaics come from the program that decoded the sample files.
--
-- A: 16 × 16 mosaic, one tile, no wavelet, layout 0, old-style headers.
-- B: 16 × 16 mosaic, one tile, 3 levels, layout 3, version 0x200: new-style
--    headers and a quantization map of 24 bytes.
private
  sampleA : List ℕ
  sampleA =
    255 ∷ 1 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 1 ∷ 224 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 0 ∷ 32 ∷ 0 ∷ 3 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷
    0 ∷ 0 ∷ 0 ∷ 120 ∷ 24 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 0 ∷ 32 ∷ 0 ∷ 3 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 40 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷
    0 ∷ 32 ∷ 0 ∷ 3 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 56 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 3 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 120 ∷ 0 ∷ 32 ∷ 0 ∷ 3 ∷ 216 ∷ 98 ∷ 194 ∷ 227 ∷ 107 ∷ 10 ∷ 66 ∷ 247 ∷ 130 ∷ 124 ∷ 103 ∷ 235 ∷
    200 ∷ 212 ∷ 77 ∷ 247 ∷ 122 ∷ 91 ∷ 149 ∷ 228 ∷ 232 ∷ 55 ∷ 129 ∷ 35 ∷ 72 ∷ 35 ∷ 193 ∷ 24 ∷ 158 ∷ 204 ∷ 64 ∷ 252 ∷ 232 ∷ 136 ∷ 251 ∷ 180 ∷ 207 ∷ 154 ∷ 230 ∷ 37 ∷ 79 ∷ 25 ∷ 186 ∷ 18 ∷ 230 ∷ 217 ∷ 175 ∷ 84 ∷ 120 ∷ 143 ∷ 25 ∷ 90 ∷
    111 ∷ 80 ∷ 156 ∷ 163 ∷ 233 ∷ 52 ∷ 247 ∷ 141 ∷ 122 ∷ 113 ∷ 221 ∷ 133 ∷ 66 ∷ 15 ∷ 206 ∷ 235 ∷ 140 ∷ 234 ∷ 3 ∷ 23 ∷ 184 ∷ 215 ∷ 102 ∷ 181 ∷ 211 ∷ 200 ∷ 171 ∷ 160 ∷ 0 ∷ 156 ∷ 126 ∷ 211 ∷ 222 ∷ 85 ∷ 62 ∷ 186 ∷ 83 ∷ 180 ∷ 222 ∷ 16 ∷
    48 ∷ 234 ∷ 145 ∷ 56 ∷ 61 ∷ 205 ∷ 247 ∷ 36 ∷ 205 ∷ 139 ∷ 114 ∷ 23 ∷ 20 ∷ 254 ∷ 81 ∷ 224 ∷ 130 ∷ 255 ∷ 238 ∷ 125 ∷ 27 ∷ 77 ∷ 141 ∷ 74 ∷ 180 ∷ 31 ∷ 140 ∷ 85 ∷ 208 ∷ 236 ∷ 138 ∷ 52 ∷ 246 ∷ 204 ∷ 154 ∷ 140 ∷ 150 ∷ 73 ∷ 113 ∷ 23 ∷
    152 ∷ 204 ∷ 98 ∷ 81 ∷ 147 ∷ 61 ∷ 74 ∷ 47 ∷ 48 ∷ 210 ∷ 47 ∷ 8 ∷ 156 ∷ 251 ∷ 168 ∷ 66 ∷ 121 ∷ 17 ∷ 22 ∷ 173 ∷ 193 ∷ 33 ∷ 224 ∷ 38 ∷ 236 ∷ 9 ∷ 215 ∷ 20 ∷ 229 ∷ 179 ∷ 236 ∷ 212 ∷ 138 ∷ 174 ∷ 100 ∷ 214 ∷ 180 ∷ 134 ∷ 70 ∷ 133 ∷
    207 ∷ 60 ∷ 217 ∷ 55 ∷ 229 ∷ 173 ∷ 150 ∷ 211 ∷ 243 ∷ 107 ∷ 148 ∷ 70 ∷ 115 ∷ 126 ∷ 169 ∷ 164 ∷ 255 ∷ 179 ∷ 234 ∷ 251 ∷ 203 ∷ 91 ∷ 21 ∷ 83 ∷ 156 ∷ 29 ∷ 124 ∷ 150 ∷ 161 ∷ 85 ∷ 216 ∷ 48 ∷ 62 ∷ 4 ∷ 187 ∷ 69 ∷ 29 ∷ 180 ∷ 56 ∷ 95 ∷
    203 ∷ 43 ∷ 85 ∷ 109 ∷ 208 ∷ 15 ∷ 25 ∷ 200 ∷ 37 ∷ 218 ∷ 178 ∷ 56 ∷ 11 ∷ 209 ∷ 146 ∷ 162 ∷ 232 ∷ 239 ∷ 136 ∷ 154 ∷ 174 ∷ 18 ∷ 6 ∷ 31 ∷ 162 ∷ 48 ∷ 155 ∷ 212 ∷ 147 ∷ 30 ∷ 100 ∷ 23 ∷ 94 ∷ 213 ∷ 251 ∷ 29 ∷ 9 ∷ 155 ∷ 5 ∷ 49 ∷
    246 ∷ 248 ∷ 47 ∷ 183 ∷ 31 ∷ 122 ∷ 53 ∷ 186 ∷ 204 ∷ 15 ∷ 239 ∷ 173 ∷ 5 ∷ 139 ∷ 108 ∷ 158 ∷ 25 ∷ 213 ∷ 66 ∷ 17 ∷ 56 ∷ 18 ∷ 165 ∷ 77 ∷ 89 ∷ 111 ∷ 46 ∷ 15 ∷ 128 ∷ 119 ∷ 10 ∷ 152 ∷ 25 ∷ 179 ∷ 252 ∷ 100 ∷ 51 ∷ 66 ∷ 91 ∷ 231 ∷
    187 ∷ 120 ∷ 214 ∷ 230 ∷ 235 ∷ 145 ∷ 43 ∷ 178 ∷ 172 ∷ 52 ∷ 247 ∷ 196 ∷ 14 ∷ 201 ∷ 173 ∷ 40 ∷ 216 ∷ 41 ∷ 87 ∷ 135 ∷ 64 ∷ 30 ∷ 152 ∷ 235 ∷ 113 ∷ 170 ∷ 44 ∷ 3 ∷ 120 ∷ 174 ∷ 104 ∷ 230 ∷ 145 ∷ 223 ∷ 130 ∷ 234 ∷ 79 ∷ 166 ∷ 91 ∷ 99 ∷
    214 ∷ 168 ∷ 64 ∷ 39 ∷ 143 ∷ 176 ∷ 3 ∷ 117 ∷ 189 ∷ 20 ∷ 85 ∷ 189 ∷ 11 ∷ 139 ∷ 71 ∷ 34 ∷ 61 ∷ 195 ∷ 244 ∷ 123 ∷ 90 ∷ 156 ∷ 73 ∷ 172 ∷ 91 ∷ 151 ∷ 242 ∷ 228 ∷ 162 ∷ 218 ∷ 158 ∷ 33 ∷ 183 ∷ 79 ∷ 99 ∷ 191 ∷ 106 ∷ 212 ∷ 166 ∷ 20 ∷
    0 ∷ 152 ∷ 49 ∷ 178 ∷ 85 ∷ 40 ∷ 61 ∷ 57 ∷ 163 ∷ 114 ∷ 96 ∷ 181 ∷ 224 ∷ 172 ∷ 145 ∷ 223 ∷ 106 ∷ 8 ∷ 102 ∷ 223 ∷ 179 ∷ 145 ∷ 107 ∷ 197 ∷ 169 ∷ 181 ∷ 11 ∷ 42 ∷ 114 ∷ 16 ∷ 66 ∷ 179 ∷ 40 ∷ 114 ∷ 135 ∷ 226 ∷ 124 ∷ 232 ∷ 143 ∷ 154 ∷
    193 ∷ 0 ∷ 226 ∷ 9 ∷ 126 ∷ 83 ∷ 79 ∷ 214 ∷ 119 ∷ 12 ∷ 207 ∷ 210 ∷ 224 ∷ 249 ∷ 207 ∷ 106 ∷ 48 ∷ 140 ∷ 255 ∷ 246 ∷ 162 ∷ 250 ∷ 21 ∷ 214 ∷ 185 ∷ 33 ∷ 252 ∷ 3 ∷ 102 ∷ 243 ∷ 173 ∷ 106 ∷ 80 ∷ 0 ∷ 54 ∷ 3 ∷ 183 ∷ 193 ∷ 0 ∷ 250 ∷
    210 ∷ 172 ∷ 135 ∷ 156 ∷ 25 ∷ 48 ∷ 30 ∷ 155 ∷ 166 ∷ 50 ∷ 223 ∷ 77 ∷ 71 ∷ 176 ∷ 250 ∷ 46 ∷ 25 ∷ 121 ∷ 218 ∷ 236 ∷ 101 ∷ 160 ∷ 20 ∷ 5 ∷ 70 ∷ 233 ∷ 115 ∷ 204 ∷ []

  sampleB : List ℕ
  sampleB =
    255 ∷ 17 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 12 ∷ 152 ∷ 0 ∷ 0 ∷ 64 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 24 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 3 ∷ 32 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷
    0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 16 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷
    32 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 48 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷
    64 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 80 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷
    96 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 112 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷
    128 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 144 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 3 ∷ 32 ∷
    24 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 0 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 16 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷
    0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 32 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 48 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷
    0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 64 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 80 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷
    0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 96 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 112 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷
    0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 128 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 144 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷
    0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 3 ∷ 32 ∷ 40 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 0 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 80 ∷ 16 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 32 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 80 ∷ 48 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 64 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 80 ∷ 80 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 96 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 80 ∷ 112 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 128 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 80 ∷ 144 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 2 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 3 ∷ 32 ∷ 56 ∷ 0 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 0 ∷ 0 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 16 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 5 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 32 ∷ 0 ∷ 0 ∷ 16 ∷
    0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 48 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 3 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 64 ∷ 0 ∷ 0 ∷ 4 ∷
    0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 80 ∷ 0 ∷ 0 ∷ 8 ∷ 0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 96 ∷ 0 ∷ 0 ∷ 8 ∷
    0 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 112 ∷ 0 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 128 ∷ 0 ∷ 0 ∷ 4 ∷
    0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 255 ∷ 19 ∷ 0 ∷ 16 ∷ 0 ∷ 0 ∷ 0 ∷ 80 ∷ 144 ∷ 0 ∷ 0 ∷ 4 ∷ 0 ∷ 0 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 0 ∷ 60 ∷ 151 ∷ 139 ∷ 33 ∷ 94 ∷ 234 ∷ 154 ∷ 121 ∷ 160 ∷ 148 ∷ 16 ∷ 155 ∷
    3 ∷ 232 ∷ 214 ∷ 120 ∷ 66 ∷ 141 ∷ 59 ∷ 49 ∷ 254 ∷ 183 ∷ 120 ∷ 138 ∷ 216 ∷ 98 ∷ 194 ∷ 227 ∷ 107 ∷ 10 ∷ 66 ∷ 247 ∷ 130 ∷ 124 ∷ 103 ∷ 235 ∷ 200 ∷ 212 ∷ 77 ∷ 247 ∷ 122 ∷ 91 ∷ 149 ∷ 228 ∷ 232 ∷ 55 ∷ 129 ∷ 35 ∷ 72 ∷ 35 ∷ 193 ∷ 24 ∷
    158 ∷ 204 ∷ 64 ∷ 252 ∷ 232 ∷ 136 ∷ 251 ∷ 180 ∷ 207 ∷ 154 ∷ 230 ∷ 37 ∷ 79 ∷ 25 ∷ 186 ∷ 18 ∷ 230 ∷ 217 ∷ 175 ∷ 84 ∷ 120 ∷ 143 ∷ 25 ∷ 90 ∷ 111 ∷ 80 ∷ 156 ∷ 163 ∷ 233 ∷ 52 ∷ 247 ∷ 141 ∷ 122 ∷ 113 ∷ 221 ∷ 133 ∷ 66 ∷ 15 ∷ 206 ∷ 235 ∷
    140 ∷ 234 ∷ 3 ∷ 23 ∷ 184 ∷ 215 ∷ 102 ∷ 181 ∷ 211 ∷ 200 ∷ 171 ∷ 160 ∷ 0 ∷ 156 ∷ 126 ∷ 211 ∷ 222 ∷ 85 ∷ 62 ∷ 186 ∷ 83 ∷ 180 ∷ 222 ∷ 16 ∷ 48 ∷ 234 ∷ 145 ∷ 56 ∷ 61 ∷ 205 ∷ 247 ∷ 36 ∷ 205 ∷ 139 ∷ 114 ∷ 23 ∷ 20 ∷ 254 ∷ 81 ∷ 224 ∷
    130 ∷ 255 ∷ 238 ∷ 125 ∷ 27 ∷ 77 ∷ 141 ∷ 74 ∷ 180 ∷ 31 ∷ 140 ∷ 85 ∷ 208 ∷ 236 ∷ 138 ∷ 52 ∷ 246 ∷ 204 ∷ 154 ∷ 140 ∷ 150 ∷ 73 ∷ 113 ∷ 23 ∷ 152 ∷ 204 ∷ 98 ∷ 81 ∷ 147 ∷ 61 ∷ 74 ∷ 47 ∷ 48 ∷ 210 ∷ 47 ∷ 8 ∷ 156 ∷ 251 ∷ 168 ∷ 66 ∷
    121 ∷ 17 ∷ 22 ∷ 173 ∷ 193 ∷ 33 ∷ 224 ∷ 38 ∷ 236 ∷ 9 ∷ 215 ∷ 20 ∷ 229 ∷ 179 ∷ 236 ∷ 212 ∷ 138 ∷ 174 ∷ 100 ∷ 214 ∷ 180 ∷ 134 ∷ 70 ∷ 133 ∷ 207 ∷ 60 ∷ 217 ∷ 55 ∷ 229 ∷ 173 ∷ 150 ∷ 211 ∷ 243 ∷ 107 ∷ 148 ∷ 70 ∷ 115 ∷ 126 ∷ 169 ∷ 164 ∷
    255 ∷ 179 ∷ 234 ∷ 251 ∷ 203 ∷ 91 ∷ 21 ∷ 83 ∷ 156 ∷ 29 ∷ 124 ∷ 150 ∷ 161 ∷ 85 ∷ 216 ∷ 48 ∷ 62 ∷ 4 ∷ 187 ∷ 69 ∷ 29 ∷ 180 ∷ 56 ∷ 95 ∷ 203 ∷ 43 ∷ 85 ∷ 109 ∷ 208 ∷ 15 ∷ 25 ∷ 200 ∷ 37 ∷ 218 ∷ 178 ∷ 56 ∷ 11 ∷ 209 ∷ 146 ∷ 162 ∷
    232 ∷ 239 ∷ 136 ∷ 154 ∷ 174 ∷ 18 ∷ 6 ∷ 31 ∷ 162 ∷ 48 ∷ 155 ∷ 212 ∷ 147 ∷ 30 ∷ 100 ∷ 23 ∷ 94 ∷ 213 ∷ 251 ∷ 29 ∷ 9 ∷ 155 ∷ 5 ∷ 49 ∷ 246 ∷ 248 ∷ 47 ∷ 183 ∷ 31 ∷ 122 ∷ 53 ∷ 186 ∷ 204 ∷ 15 ∷ 239 ∷ 173 ∷ 5 ∷ 139 ∷ 108 ∷ 158 ∷
    25 ∷ 213 ∷ 66 ∷ 17 ∷ 56 ∷ 18 ∷ 165 ∷ 77 ∷ 89 ∷ 111 ∷ 46 ∷ 15 ∷ 128 ∷ 119 ∷ 10 ∷ 152 ∷ 25 ∷ 179 ∷ 252 ∷ 100 ∷ 51 ∷ 66 ∷ 91 ∷ 231 ∷ 187 ∷ 120 ∷ 214 ∷ 230 ∷ 235 ∷ 145 ∷ 43 ∷ 178 ∷ 172 ∷ 52 ∷ 247 ∷ 196 ∷ 14 ∷ 201 ∷ 173 ∷ 40 ∷
    216 ∷ 41 ∷ 87 ∷ 135 ∷ 64 ∷ 30 ∷ 152 ∷ 235 ∷ 113 ∷ 170 ∷ 44 ∷ 3 ∷ 120 ∷ 174 ∷ 104 ∷ 230 ∷ 145 ∷ 223 ∷ 130 ∷ 234 ∷ 79 ∷ 166 ∷ 91 ∷ 99 ∷ 214 ∷ 168 ∷ 64 ∷ 39 ∷ 143 ∷ 176 ∷ 3 ∷ 117 ∷ 189 ∷ 20 ∷ 85 ∷ 189 ∷ 11 ∷ 139 ∷ 71 ∷ 34 ∷
    61 ∷ 195 ∷ 244 ∷ 123 ∷ 90 ∷ 156 ∷ 73 ∷ 172 ∷ 91 ∷ 151 ∷ 242 ∷ 228 ∷ 162 ∷ 218 ∷ 158 ∷ 33 ∷ 183 ∷ 79 ∷ 99 ∷ 191 ∷ 106 ∷ 212 ∷ 166 ∷ 20 ∷ 0 ∷ 152 ∷ 49 ∷ 178 ∷ 85 ∷ 40 ∷ 61 ∷ 57 ∷ 163 ∷ 114 ∷ 96 ∷ 181 ∷ 224 ∷ 172 ∷ 145 ∷ 223 ∷
    106 ∷ 8 ∷ 102 ∷ 223 ∷ 179 ∷ 145 ∷ 107 ∷ 197 ∷ 169 ∷ 181 ∷ 11 ∷ 42 ∷ 114 ∷ 16 ∷ 66 ∷ 179 ∷ 40 ∷ 114 ∷ 135 ∷ 226 ∷ 124 ∷ 232 ∷ 143 ∷ 154 ∷ 193 ∷ 0 ∷ 226 ∷ 9 ∷ 126 ∷ 83 ∷ 79 ∷ 214 ∷ 119 ∷ 12 ∷ 207 ∷ 210 ∷ 224 ∷ 249 ∷ 207 ∷ 106 ∷
    48 ∷ 140 ∷ 255 ∷ 246 ∷ 162 ∷ 250 ∷ 21 ∷ 214 ∷ 185 ∷ 33 ∷ 252 ∷ 3 ∷ 102 ∷ 243 ∷ 173 ∷ 106 ∷ 80 ∷ 0 ∷ 54 ∷ 3 ∷ 183 ∷ 193 ∷ 0 ∷ 250 ∷ 210 ∷ 172 ∷ 135 ∷ 156 ∷ 25 ∷ 48 ∷ 30 ∷ 155 ∷ 166 ∷ 50 ∷ 223 ∷ 77 ∷ 71 ∷ 176 ∷ 250 ∷ 46 ∷
    25 ∷ 121 ∷ 218 ∷ 236 ∷ 101 ∷ 160 ∷ 20 ∷ 5 ∷ 70 ∷ 233 ∷ 115 ∷ 204 ∷ 202 ∷ 29 ∷ 220 ∷ 65 ∷ 34 ∷ 167 ∷ 133 ∷ 209 ∷ 166 ∷ 165 ∷ 88 ∷ 29 ∷ 223 ∷ 39 ∷ 71 ∷ 217 ∷ 4 ∷ 10 ∷ 10 ∷ 52 ∷ 174 ∷ 66 ∷ 142 ∷ 80 ∷ 242 ∷ 93 ∷ 240 ∷ 145 ∷
    232 ∷ 217 ∷ 10 ∷ 216 ∷ 191 ∷ 246 ∷ 179 ∷ 155 ∷ 167 ∷ 126 ∷ 182 ∷ 164 ∷ 231 ∷ 117 ∷ 163 ∷ 111 ∷ 95 ∷ 223 ∷ 137 ∷ 45 ∷ 53 ∷ 96 ∷ 150 ∷ 74 ∷ 2 ∷ 35 ∷ 38 ∷ 69 ∷ 85 ∷ 86 ∷ 202 ∷ 94 ∷ 183 ∷ 23 ∷ 86 ∷ 199 ∷ 158 ∷ 9 ∷ 10 ∷ 69 ∷
    41 ∷ 38 ∷ 251 ∷ 149 ∷ 74 ∷ 92 ∷ 101 ∷ 253 ∷ 140 ∷ 33 ∷ 75 ∷ 29 ∷ 122 ∷ 187 ∷ 61 ∷ 239 ∷ 12 ∷ 78 ∷ 45 ∷ 219 ∷ 133 ∷ 186 ∷ 18 ∷ 77 ∷ 103 ∷ 213 ∷ 84 ∷ 76 ∷ 106 ∷ 27 ∷ 25 ∷ 143 ∷ 232 ∷ 123 ∷ 121 ∷ 86 ∷ 215 ∷ 204 ∷ 249 ∷ 207 ∷
    87 ∷ 31 ∷ 122 ∷ 29 ∷ 179 ∷ 127 ∷ 109 ∷ 9 ∷ 77 ∷ 85 ∷ 188 ∷ 175 ∷ 228 ∷ 39 ∷ 235 ∷ 42 ∷ 160 ∷ 144 ∷ 96 ∷ 206 ∷ 249 ∷ 253 ∷ 163 ∷ 22 ∷ 16 ∷ 206 ∷ 21 ∷ 50 ∷ 191 ∷ 56 ∷ 15 ∷ 98 ∷ 2 ∷ 25 ∷ 100 ∷ 142 ∷ 132 ∷ 74 ∷ 114 ∷ 235 ∷
    125 ∷ 201 ∷ 149 ∷ 182 ∷ 173 ∷ 55 ∷ 108 ∷ 21 ∷ 94 ∷ 56 ∷ 253 ∷ 255 ∷ 66 ∷ 149 ∷ 198 ∷ 42 ∷ 110 ∷ 49 ∷ 91 ∷ 29 ∷ 16 ∷ 210 ∷ 221 ∷ 218 ∷ 179 ∷ 7 ∷ 231 ∷ 134 ∷ 115 ∷ 192 ∷ 173 ∷ 51 ∷ 30 ∷ 127 ∷ 101 ∷ 65 ∷ 53 ∷ 164 ∷ 10 ∷ 255 ∷
    242 ∷ 204 ∷ 55 ∷ 159 ∷ 37 ∷ 26 ∷ 50 ∷ 117 ∷ 96 ∷ 92 ∷ 139 ∷ 211 ∷ 38 ∷ 26 ∷ 253 ∷ 152 ∷ 251 ∷ 124 ∷ 37 ∷ 144 ∷ 103 ∷ 163 ∷ 174 ∷ 108 ∷ 224 ∷ 133 ∷ 126 ∷ 173 ∷ 234 ∷ 227 ∷ 82 ∷ 213 ∷ 127 ∷ 255 ∷ 127 ∷ 162 ∷ 171 ∷ 223 ∷ 51 ∷ 138 ∷
    156 ∷ 238 ∷ 56 ∷ 2 ∷ 87 ∷ 180 ∷ 246 ∷ 191 ∷ 230 ∷ 81 ∷ 209 ∷ 82 ∷ 9 ∷ 134 ∷ 37 ∷ 223 ∷ 65 ∷ 154 ∷ 200 ∷ 39 ∷ 215 ∷ 97 ∷ 149 ∷ 75 ∷ 183 ∷ 180 ∷ 206 ∷ 120 ∷ 16 ∷ 204 ∷ 21 ∷ 132 ∷ 222 ∷ 234 ∷ 10 ∷ 16 ∷ 57 ∷ 33 ∷ 10 ∷ 76 ∷
    3 ∷ 194 ∷ 216 ∷ 114 ∷ 84 ∷ 220 ∷ 41 ∷ 204 ∷ 38 ∷ 222 ∷ 167 ∷ 117 ∷ 247 ∷ 95 ∷ 129 ∷ 97 ∷ 230 ∷ 135 ∷ 128 ∷ 8 ∷ 146 ∷ 23 ∷ 173 ∷ 203 ∷ 206 ∷ 132 ∷ 194 ∷ 153 ∷ 253 ∷ 19 ∷ 191 ∷ 109 ∷ 231 ∷ 193 ∷ 52 ∷ 74 ∷ 137 ∷ 230 ∷ 153 ∷ 106 ∷
    211 ∷ 248 ∷ 123 ∷ 216 ∷ 202 ∷ 248 ∷ 99 ∷ 155 ∷ 150 ∷ 59 ∷ 217 ∷ 221 ∷ 204 ∷ 5 ∷ 168 ∷ 226 ∷ 0 ∷ 189 ∷ 46 ∷ 77 ∷ 129 ∷ 145 ∷ 65 ∷ 85 ∷ 16 ∷ 126 ∷ 220 ∷ 67 ∷ 241 ∷ 211 ∷ 77 ∷ 197 ∷ 104 ∷ 98 ∷ 207 ∷ 98 ∷ 15 ∷ 41 ∷ 164 ∷ 239 ∷
    32 ∷ 61 ∷ 73 ∷ 186 ∷ 212 ∷ 85 ∷ 14 ∷ 241 ∷ 9 ∷ 123 ∷ 106 ∷ 36 ∷ 125 ∷ 227 ∷ 221 ∷ 154 ∷ 183 ∷ 20 ∷ 172 ∷ 178 ∷ 38 ∷ 207 ∷ 252 ∷ 90 ∷ 105 ∷ 9 ∷ 156 ∷ 119 ∷ 98 ∷ 117 ∷ 12 ∷ 25 ∷ 120 ∷ 199 ∷ 38 ∷ 5 ∷ 8 ∷ 153 ∷ 158 ∷ 33 ∷
    161 ∷ 82 ∷ 26 ∷ 179 ∷ 140 ∷ 166 ∷ 88 ∷ 49 ∷ 98 ∷ 200 ∷ 198 ∷ 199 ∷ 125 ∷ 28 ∷ 225 ∷ 15 ∷ 156 ∷ 179 ∷ 119 ∷ 157 ∷ 161 ∷ 239 ∷ 86 ∷ 166 ∷ 31 ∷ 248 ∷ 174 ∷ 182 ∷ 159 ∷ 75 ∷ 201 ∷ 217 ∷ 32 ∷ 245 ∷ 233 ∷ 99 ∷ 204 ∷ 75 ∷ 234 ∷ 190 ∷
    223 ∷ 245 ∷ 174 ∷ 251 ∷ 207 ∷ 31 ∷ 132 ∷ 220 ∷ 201 ∷ 254 ∷ 48 ∷ 9 ∷ 200 ∷ 100 ∷ 113 ∷ 95 ∷ 193 ∷ 48 ∷ 116 ∷ 91 ∷ 202 ∷ 161 ∷ 19 ∷ 244 ∷ 11 ∷ 230 ∷ 239 ∷ 10 ∷ 124 ∷ 65 ∷ 230 ∷ 6 ∷ 241 ∷ 133 ∷ 170 ∷ 145 ∷ 146 ∷ 224 ∷ 55 ∷ 58 ∷
    23 ∷ 198 ∷ 209 ∷ 226 ∷ 227 ∷ 160 ∷ 199 ∷ 128 ∷ 178 ∷ 134 ∷ 107 ∷ 129 ∷ 78 ∷ 242 ∷ 29 ∷ 37 ∷ 109 ∷ 228 ∷ 144 ∷ 108 ∷ 236 ∷ 21 ∷ 239 ∷ 26 ∷ 106 ∷ 16 ∷ 25 ∷ 106 ∷ 198 ∷ 39 ∷ 187 ∷ 244 ∷ 7 ∷ 202 ∷ 114 ∷ 110 ∷ 175 ∷ 106 ∷ 7 ∷ 127 ∷
    235 ∷ 221 ∷ 246 ∷ 83 ∷ 184 ∷ 64 ∷ 20 ∷ 90 ∷ 18 ∷ 31 ∷ 91 ∷ 177 ∷ 7 ∷ 88 ∷ 89 ∷ 45 ∷ 2 ∷ 212 ∷ 249 ∷ 59 ∷ 209 ∷ 93 ∷ 18 ∷ 152 ∷ 228 ∷ 36 ∷ 53 ∷ 0 ∷ 52 ∷ 168 ∷ 172 ∷ 187 ∷ 240 ∷ 230 ∷ 31 ∷ 191 ∷ 1 ∷ 75 ∷ 94 ∷ 176 ∷
    6 ∷ 238 ∷ 154 ∷ 59 ∷ 219 ∷ 36 ∷ 47 ∷ 116 ∷ 28 ∷ 122 ∷ 88 ∷ 181 ∷ 245 ∷ 66 ∷ 33 ∷ 7 ∷ 247 ∷ 53 ∷ 92 ∷ 85 ∷ 121 ∷ 245 ∷ 74 ∷ 75 ∷ 239 ∷ 224 ∷ 245 ∷ 141 ∷ 162 ∷ 83 ∷ 47 ∷ 151 ∷ 254 ∷ 20 ∷ 26 ∷ 136 ∷ 148 ∷ 78 ∷ 40 ∷ 96 ∷
    229 ∷ 37 ∷ 242 ∷ 32 ∷ 205 ∷ 57 ∷ 80 ∷ 130 ∷ 62 ∷ 60 ∷ 193 ∷ 47 ∷ 74 ∷ 95 ∷ 107 ∷ 169 ∷ 11 ∷ 220 ∷ 33 ∷ 153 ∷ 5 ∷ 100 ∷ 19 ∷ 179 ∷ 18 ∷ 33 ∷ 107 ∷ 76 ∷ 140 ∷ 106 ∷ 189 ∷ 237 ∷ 36 ∷ 151 ∷ 108 ∷ 76 ∷ 163 ∷ 90 ∷ 21 ∷ 63 ∷
    113 ∷ 161 ∷ 94 ∷ 163 ∷ 242 ∷ 135 ∷ 14 ∷ 96 ∷ 104 ∷ 2 ∷ 106 ∷ 246 ∷ 186 ∷ 230 ∷ 82 ∷ 112 ∷ 52 ∷ 95 ∷ 75 ∷ 243 ∷ 120 ∷ 23 ∷ 243 ∷ 47 ∷ 203 ∷ 27 ∷ 70 ∷ 28 ∷ 142 ∷ 155 ∷ 176 ∷ 39 ∷ 203 ∷ 179 ∷ 114 ∷ 237 ∷ 102 ∷ 47 ∷ 196 ∷ 107 ∷
    110 ∷ 44 ∷ 63 ∷ 245 ∷ 116 ∷ 87 ∷ 239 ∷ 133 ∷ 36 ∷ 90 ∷ 118 ∷ 161 ∷ 163 ∷ 22 ∷ 123 ∷ 193 ∷ 52 ∷ 75 ∷ 0 ∷ 212 ∷ 178 ∷ 114 ∷ 158 ∷ 118 ∷ 1 ∷ 55 ∷ 76 ∷ 29 ∷ 196 ∷ 250 ∷ 161 ∷ 77 ∷ 139 ∷ 155 ∷ 39 ∷ 108 ∷ 180 ∷ 192 ∷ 120 ∷ 23 ∷
    173 ∷ 127 ∷ 194 ∷ 245 ∷ 59 ∷ 139 ∷ 195 ∷ 103 ∷ 71 ∷ 161 ∷ 251 ∷ 5 ∷ 30 ∷ 69 ∷ 226 ∷ 171 ∷ 10 ∷ 0 ∷ 65 ∷ 101 ∷ 134 ∷ 227 ∷ 148 ∷ 181 ∷ 101 ∷ 113 ∷ 26 ∷ 191 ∷ 64 ∷ 90 ∷ 72 ∷ 223 ∷ 193 ∷ 172 ∷ 232 ∷ 50 ∷ 152 ∷ 21 ∷ 9 ∷ 18 ∷
    202 ∷ 67 ∷ 78 ∷ 136 ∷ 87 ∷ 30 ∷ 135 ∷ 220 ∷ 63 ∷ 228 ∷ 235 ∷ 195 ∷ 41 ∷ 17 ∷ 106 ∷ 220 ∷ 74 ∷ 72 ∷ 133 ∷ 34 ∷ 146 ∷ 133 ∷ 160 ∷ 53 ∷ 136 ∷ 26 ∷ 105 ∷ 244 ∷ 162 ∷ 139 ∷ 103 ∷ 189 ∷ 199 ∷ 231 ∷ 201 ∷ 71 ∷ 74 ∷ 113 ∷ 95 ∷ 145 ∷
    160 ∷ 35 ∷ 40 ∷ 31 ∷ 178 ∷ 30 ∷ 97 ∷ 102 ∷ 151 ∷ 119 ∷ 35 ∷ 143 ∷ 171 ∷ 76 ∷ 90 ∷ 161 ∷ 121 ∷ 190 ∷ 106 ∷ 55 ∷ 122 ∷ 125 ∷ 177 ∷ 128 ∷ 81 ∷ 126 ∷ 166 ∷ 245 ∷ 15 ∷ 113 ∷ 76 ∷ 36 ∷ 190 ∷ 126 ∷ 13 ∷ 227 ∷ 159 ∷ 55 ∷ 6 ∷ 90 ∷
    120 ∷ 100 ∷ 227 ∷ 254 ∷ 2 ∷ 216 ∷ 134 ∷ 250 ∷ 17 ∷ 175 ∷ 221 ∷ 20 ∷ 175 ∷ 243 ∷ 189 ∷ 236 ∷ 171 ∷ 101 ∷ 1 ∷ 92 ∷ 10 ∷ 29 ∷ 158 ∷ 0 ∷ 255 ∷ 69 ∷ 223 ∷ 163 ∷ 179 ∷ 74 ∷ 186 ∷ 230 ∷ 58 ∷ 36 ∷ 192 ∷ 146 ∷ 73 ∷ 48 ∷ 26 ∷ 111 ∷
    117 ∷ 183 ∷ 84 ∷ 98 ∷ 43 ∷ 84 ∷ 107 ∷ 165 ∷ 229 ∷ 175 ∷ 111 ∷ 37 ∷ 114 ∷ 238 ∷ 181 ∷ 37 ∷ 134 ∷ 80 ∷ 33 ∷ 53 ∷ 233 ∷ 47 ∷ 113 ∷ 89 ∷ 202 ∷ 251 ∷ 99 ∷ 109 ∷ 206 ∷ 125 ∷ 99 ∷ 186 ∷ 56 ∷ 203 ∷ 50 ∷ 112 ∷ 240 ∷ 52 ∷ 150 ∷ 181 ∷
    12 ∷ 231 ∷ 99 ∷ 8 ∷ 59 ∷ 162 ∷ 21 ∷ 222 ∷ 47 ∷ 93 ∷ 14 ∷ 190 ∷ 163 ∷ 173 ∷ 44 ∷ 59 ∷ 156 ∷ 76 ∷ 156 ∷ 22 ∷ 180 ∷ 222 ∷ 131 ∷ 192 ∷ 72 ∷ 197 ∷ 224 ∷ 226 ∷ 90 ∷ 105 ∷ 117 ∷ 13 ∷ 161 ∷ 178 ∷ 132 ∷ 170 ∷ 244 ∷ 166 ∷ 244 ∷ 140 ∷
    238 ∷ 188 ∷ 239 ∷ 110 ∷ 148 ∷ 116 ∷ 125 ∷ 65 ∷ 180 ∷ 121 ∷ 55 ∷ 86 ∷ 68 ∷ 10 ∷ 11 ∷ 13 ∷ 41 ∷ 89 ∷ 0 ∷ 74 ∷ 167 ∷ 1 ∷ 35 ∷ 16 ∷ 201 ∷ 109 ∷ 174 ∷ 56 ∷ 248 ∷ 155 ∷ 101 ∷ 142 ∷ 235 ∷ 56 ∷ 116 ∷ 49 ∷ 86 ∷ 155 ∷ 26 ∷ 155 ∷
    226 ∷ 21 ∷ 203 ∷ 81 ∷ 82 ∷ 137 ∷ 116 ∷ 228 ∷ 83 ∷ 65 ∷ 7 ∷ 133 ∷ 11 ∷ 48 ∷ 94 ∷ 20 ∷ 53 ∷ 222 ∷ 134 ∷ 88 ∷ 48 ∷ 214 ∷ 51 ∷ 64 ∷ 172 ∷ 186 ∷ 188 ∷ 77 ∷ 79 ∷ 132 ∷ 220 ∷ 98 ∷ 65 ∷ 123 ∷ 88 ∷ 223 ∷ 182 ∷ 61 ∷ 11 ∷ 78 ∷
    239 ∷ 141 ∷ 18 ∷ 2 ∷ 117 ∷ 126 ∷ 185 ∷ 112 ∷ 12 ∷ 234 ∷ 207 ∷ 105 ∷ 250 ∷ 126 ∷ 117 ∷ 112 ∷ 30 ∷ 21 ∷ 20 ∷ 61 ∷ 25 ∷ 211 ∷ 195 ∷ 39 ∷ 105 ∷ 226 ∷ 235 ∷ 54 ∷ 112 ∷ 156 ∷ 19 ∷ 209 ∷ 109 ∷ 143 ∷ 193 ∷ 226 ∷ 212 ∷ 100 ∷ 10 ∷ 245 ∷
    46 ∷ 63 ∷ 125 ∷ 56 ∷ 32 ∷ 215 ∷ 222 ∷ 71 ∷ 239 ∷ 90 ∷ 81 ∷ 254 ∷ 111 ∷ 27 ∷ 142 ∷ 230 ∷ 73 ∷ 156 ∷ 138 ∷ 201 ∷ 51 ∷ 182 ∷ 75 ∷ 199 ∷ 113 ∷ 131 ∷ 154 ∷ 118 ∷ 137 ∷ 162 ∷ 66 ∷ 69 ∷ 59 ∷ 4 ∷ 30 ∷ 157 ∷ 200 ∷ 182 ∷ 25 ∷ 44 ∷
    187 ∷ 106 ∷ 63 ∷ 55 ∷ 72 ∷ 225 ∷ 188 ∷ 255 ∷ 168 ∷ 1 ∷ 189 ∷ 137 ∷ 131 ∷ 109 ∷ 219 ∷ 12 ∷ 31 ∷ 98 ∷ 165 ∷ 69 ∷ 30 ∷ 248 ∷ 188 ∷ 144 ∷ 91 ∷ 58 ∷ 172 ∷ 183 ∷ 180 ∷ 139 ∷ 169 ∷ 72 ∷ 56 ∷ 189 ∷ 212 ∷ 230 ∷ 61 ∷ 16 ∷ 132 ∷ 78 ∷
    172 ∷ 83 ∷ 59 ∷ 95 ∷ 160 ∷ 122 ∷ 73 ∷ 149 ∷ 43 ∷ 35 ∷ 207 ∷ 3 ∷ 141 ∷ 129 ∷ 83 ∷ 93 ∷ 149 ∷ 162 ∷ 6 ∷ 207 ∷ 33 ∷ 224 ∷ 101 ∷ 39 ∷ 249 ∷ 45 ∷ 130 ∷ 253 ∷ 19 ∷ 34 ∷ 195 ∷ 52 ∷ 200 ∷ 234 ∷ 198 ∷ 127 ∷ 145 ∷ 196 ∷ 178 ∷ 248 ∷
    54 ∷ 60 ∷ 187 ∷ 33 ∷ 208 ∷ 59 ∷ 194 ∷ 98 ∷ 90 ∷ 155 ∷ 151 ∷ 33 ∷ 161 ∷ 127 ∷ 230 ∷ 234 ∷ 27 ∷ 157 ∷ 213 ∷ 6 ∷ 134 ∷ 152 ∷ 91 ∷ 125 ∷ 116 ∷ 79 ∷ 3 ∷ 245 ∷ 56 ∷ 142 ∷ 167 ∷ 41 ∷ 169 ∷ 225 ∷ 126 ∷ 207 ∷ 244 ∷ 188 ∷ 123 ∷ 139 ∷
    80 ∷ 180 ∷ 217 ∷ 20 ∷ 66 ∷ 35 ∷ 154 ∷ 102 ∷ 180 ∷ 48 ∷ 210 ∷ 81 ∷ 201 ∷ 74 ∷ 98 ∷ 241 ∷ 15 ∷ 53 ∷ 9 ∷ 80 ∷ 185 ∷ 191 ∷ 246 ∷ 63 ∷ 87 ∷ 220 ∷ 112 ∷ 171 ∷ 185 ∷ 168 ∷ 168 ∷ 57 ∷ 66 ∷ 88 ∷ 171 ∷ 41 ∷ 78 ∷ 4 ∷ 91 ∷ 146 ∷
    138 ∷ 14 ∷ 187 ∷ 161 ∷ 38 ∷ 90 ∷ 5 ∷ 125 ∷ 160 ∷ 15 ∷ 6 ∷ 61 ∷ 11 ∷ 3 ∷ 57 ∷ 242 ∷ 167 ∷ 83 ∷ 17 ∷ 210 ∷ 15 ∷ 88 ∷ 248 ∷ 169 ∷ 108 ∷ 34 ∷ 228 ∷ 236 ∷ 55 ∷ 114 ∷ 111 ∷ 36 ∷ 91 ∷ 79 ∷ 45 ∷ 166 ∷ 84 ∷ 186 ∷ 252 ∷ 201 ∷
    191 ∷ 104 ∷ 97 ∷ 2 ∷ 104 ∷ 228 ∷ 67 ∷ 136 ∷ 136 ∷ 205 ∷ 188 ∷ 251 ∷ 175 ∷ 180 ∷ 118 ∷ 194 ∷ 10 ∷ 144 ∷ 235 ∷ 31 ∷ 104 ∷ 244 ∷ 99 ∷ 43 ∷ 0 ∷ 128 ∷ 35 ∷ 159 ∷ 222 ∷ 169 ∷ 131 ∷ 215 ∷ 187 ∷ 179 ∷ 37 ∷ 20 ∷ 84 ∷ 60 ∷ 215 ∷ 212 ∷
    210 ∷ 45 ∷ 63 ∷ 242 ∷ 5 ∷ 244 ∷ 206 ∷ 229 ∷ 43 ∷ 190 ∷ 201 ∷ 214 ∷ 175 ∷ 143 ∷ 43 ∷ 183 ∷ 20 ∷ 109 ∷ 237 ∷ 221 ∷ 153 ∷ 26 ∷ 158 ∷ 160 ∷ 117 ∷ 181 ∷ 38 ∷ 157 ∷ 154 ∷ 10 ∷ 64 ∷ 87 ∷ 206 ∷ 188 ∷ 187 ∷ 96 ∷ 6 ∷ 160 ∷ 238 ∷ 227 ∷
    9 ∷ 127 ∷ 22 ∷ 91 ∷ 74 ∷ 171 ∷ 38 ∷ 117 ∷ 60 ∷ 129 ∷ 91 ∷ 41 ∷ 188 ∷ 192 ∷ 103 ∷ 86 ∷ 69 ∷ 205 ∷ 126 ∷ 241 ∷ 100 ∷ 3 ∷ 79 ∷ 135 ∷ 230 ∷ 73 ∷ 140 ∷ 120 ∷ 250 ∷ 8 ∷ 197 ∷ 136 ∷ 146 ∷ 141 ∷ 67 ∷ 239 ∷ 175 ∷ 9 ∷ 116 ∷ 101 ∷
    184 ∷ 30 ∷ 103 ∷ 88 ∷ 126 ∷ 13 ∷ 5 ∷ 69 ∷ 189 ∷ 254 ∷ 8 ∷ 65 ∷ 174 ∷ 174 ∷ 148 ∷ 179 ∷ 198 ∷ 237 ∷ 74 ∷ 254 ∷ 175 ∷ 195 ∷ 53 ∷ 195 ∷ 135 ∷ 132 ∷ 87 ∷ 98 ∷ 250 ∷ 213 ∷ 248 ∷ 64 ∷ 53 ∷ 29 ∷ 144 ∷ 251 ∷ 84 ∷ 206 ∷ 247 ∷ 241 ∷
    236 ∷ 62 ∷ 150 ∷ 172 ∷ 184 ∷ 136 ∷ 174 ∷ 224 ∷ 90 ∷ 41 ∷ 234 ∷ 222 ∷ 230 ∷ 39 ∷ 84 ∷ 216 ∷ 191 ∷ 209 ∷ 2 ∷ 149 ∷ 208 ∷ 13 ∷ 144 ∷ 39 ∷ 243 ∷ 88 ∷ 92 ∷ 74 ∷ 160 ∷ 75 ∷ 82 ∷ 126 ∷ 200 ∷ 103 ∷ 153 ∷ 110 ∷ 252 ∷ 43 ∷ 0 ∷ 201 ∷
    36 ∷ 145 ∷ 11 ∷ 113 ∷ 32 ∷ 87 ∷ 237 ∷ 2 ∷ 242 ∷ 184 ∷ 122 ∷ 232 ∷ 242 ∷ 170 ∷ 209 ∷ 169 ∷ 199 ∷ 65 ∷ 191 ∷ 156 ∷ 48 ∷ 17 ∷ 140 ∷ 239 ∷ 108 ∷ 71 ∷ 243 ∷ 212 ∷ 44 ∷ 135 ∷ 43 ∷ 16 ∷ 168 ∷ 163 ∷ 40 ∷ 148 ∷ 28 ∷ 241 ∷ 129 ∷ 161 ∷
    203 ∷ 139 ∷ 154 ∷ 98 ∷ 193 ∷ 111 ∷ 68 ∷ 79 ∷ 72 ∷ 3 ∷ 109 ∷ 199 ∷ 253 ∷ 209 ∷ 183 ∷ 71 ∷ 242 ∷ 66 ∷ 137 ∷ 134 ∷ 141 ∷ 81 ∷ 253 ∷ 87 ∷ 48 ∷ 180 ∷ 200 ∷ 110 ∷ 202 ∷ 36 ∷ 216 ∷ 1 ∷ 192 ∷ 130 ∷ 39 ∷ 200 ∷ 169 ∷ 179 ∷ 236 ∷ 200 ∷
    144 ∷ 98 ∷ 92 ∷ 118 ∷ 243 ∷ 9 ∷ 143 ∷ 233 ∷ 105 ∷ 162 ∷ 157 ∷ 204 ∷ 205 ∷ 194 ∷ 58 ∷ 230 ∷ 4 ∷ 92 ∷ 135 ∷ 251 ∷ 240 ∷ 40 ∷ 174 ∷ 49 ∷ 161 ∷ 90 ∷ 160 ∷ 179 ∷ 127 ∷ 4 ∷ 187 ∷ 188 ∷ 63 ∷ 146 ∷ 228 ∷ 61 ∷ 70 ∷ 47 ∷ 241 ∷ 194 ∷
    237 ∷ 107 ∷ 19 ∷ 146 ∷ 114 ∷ 60 ∷ 190 ∷ 182 ∷ 115 ∷ 221 ∷ 130 ∷ 229 ∷ 206 ∷ 207 ∷ 180 ∷ 25 ∷ 245 ∷ 48 ∷ 42 ∷ 112 ∷ 236 ∷ 16 ∷ 237 ∷ 109 ∷ 162 ∷ 101 ∷ 240 ∷ 69 ∷ 64 ∷ 111 ∷ 225 ∷ 193 ∷ 198 ∷ 91 ∷ 156 ∷ 83 ∷ 23 ∷ 78 ∷ 7 ∷ 126 ∷
    2 ∷ 195 ∷ 64 ∷ 51 ∷ 195 ∷ 101 ∷ 98 ∷ 111 ∷ 198 ∷ 162 ∷ 160 ∷ 172 ∷ 99 ∷ 178 ∷ 225 ∷ 210 ∷ 9 ∷ 149 ∷ 119 ∷ 90 ∷ 212 ∷ 145 ∷ 32 ∷ 144 ∷ 181 ∷ 71 ∷ 83 ∷ 210 ∷ 6 ∷ 101 ∷ 121 ∷ 235 ∷ 133 ∷ 34 ∷ 10 ∷ 20 ∷ 144 ∷ 221 ∷ 88 ∷ 92 ∷
    1 ∷ 17 ∷ 48 ∷ 183 ∷ 28 ∷ 171 ∷ 138 ∷ 120 ∷ 11 ∷ 80 ∷ 237 ∷ 215 ∷ 216 ∷ 244 ∷ 241 ∷ 6 ∷ 80 ∷ 100 ∷ 231 ∷ 32 ∷ 251 ∷ 254 ∷ 195 ∷ 162 ∷ 70 ∷ 104 ∷ 171 ∷ 36 ∷ 152 ∷ 37 ∷ 103 ∷ 221 ∷ 78 ∷ 130 ∷ 15 ∷ 41 ∷ 32 ∷ 228 ∷ 34 ∷ 233 ∷
    123 ∷ 180 ∷ 164 ∷ 183 ∷ 195 ∷ 185 ∷ 11 ∷ 186 ∷ 210 ∷ 133 ∷ 11 ∷ 210 ∷ 142 ∷ 176 ∷ 190 ∷ 178 ∷ 161 ∷ 99 ∷ 243 ∷ 46 ∷ 88 ∷ 204 ∷ 149 ∷ 208 ∷ 21 ∷ 20 ∷ 143 ∷ 44 ∷ 208 ∷ 67 ∷ 51 ∷ 204 ∷ 66 ∷ 83 ∷ 179 ∷ 181 ∷ 64 ∷ 200 ∷ 66 ∷ 132 ∷
    239 ∷ 116 ∷ 255 ∷ 232 ∷ 39 ∷ 193 ∷ 230 ∷ 114 ∷ 141 ∷ 39 ∷ 9 ∷ 161 ∷ 149 ∷ 45 ∷ 164 ∷ 131 ∷ 8 ∷ 229 ∷ 193 ∷ 80 ∷ 209 ∷ 242 ∷ 18 ∷ 49 ∷ 165 ∷ 202 ∷ 116 ∷ 156 ∷ 61 ∷ 207 ∷ 117 ∷ 133 ∷ 40 ∷ 181 ∷ 85 ∷ 233 ∷ 167 ∷ 34 ∷ 121 ∷ 197 ∷
    142 ∷ 14 ∷ 139 ∷ 21 ∷ 210 ∷ 132 ∷ 87 ∷ 0 ∷ 208 ∷ 198 ∷ 20 ∷ 26 ∷ 109 ∷ 155 ∷ 90 ∷ 145 ∷ 115 ∷ 85 ∷ 213 ∷ 96 ∷ 131 ∷ 92 ∷ 252 ∷ 215 ∷ 220 ∷ 162 ∷ 30 ∷ 34 ∷ 81 ∷ 236 ∷ 5 ∷ 46 ∷ 187 ∷ 32 ∷ 4 ∷ 86 ∷ 226 ∷ 155 ∷ 49 ∷ 11 ∷
    105 ∷ 165 ∷ 15 ∷ 178 ∷ 79 ∷ 203 ∷ 99 ∷ 233 ∷ 13 ∷ 153 ∷ 196 ∷ 203 ∷ 182 ∷ 43 ∷ 91 ∷ 235 ∷ 213 ∷ 237 ∷ 19 ∷ 104 ∷ 13 ∷ 112 ∷ 90 ∷ 154 ∷ 230 ∷ 158 ∷ 193 ∷ 65 ∷ 172 ∷ 79 ∷ 144 ∷ 217 ∷ 205 ∷ 116 ∷ 105 ∷ 46 ∷ 7 ∷ 116 ∷ 205 ∷ 67 ∷
    48 ∷ 243 ∷ 99 ∷ 16 ∷ 91 ∷ 24 ∷ 31 ∷ 6 ∷ 89 ∷ 5 ∷ 45 ∷ 103 ∷ 157 ∷ 176 ∷ 167 ∷ 229 ∷ 3 ∷ 82 ∷ 116 ∷ 202 ∷ 141 ∷ 190 ∷ 223 ∷ 177 ∷ 126 ∷ 121 ∷ 20 ∷ 219 ∷ 13 ∷ 137 ∷ 220 ∷ 102 ∷ 202 ∷ 200 ∷ 219 ∷ 236 ∷ 67 ∷ 7 ∷ 165 ∷ 132 ∷
    24 ∷ 214 ∷ 211 ∷ 20 ∷ 85 ∷ 91 ∷ 244 ∷ 25 ∷ 120 ∷ 247 ∷ 8 ∷ 39 ∷ 232 ∷ 132 ∷ 160 ∷ 206 ∷ 73 ∷ 245 ∷ 9 ∷ 0 ∷ 96 ∷ 86 ∷ 40 ∷ 241 ∷ 140 ∷ 178 ∷ 37 ∷ 41 ∷ 44 ∷ 199 ∷ 235 ∷ 40 ∷ 163 ∷ 174 ∷ 62 ∷ 241 ∷ 224 ∷ 239 ∷ 159 ∷ 84 ∷
    242 ∷ 6 ∷ 123 ∷ 245 ∷ 227 ∷ 160 ∷ 173 ∷ 101 ∷ 11 ∷ 57 ∷ 61 ∷ 162 ∷ 72 ∷ 84 ∷ 43 ∷ 247 ∷ 60 ∷ 90 ∷ 57 ∷ 41 ∷ 224 ∷ 107 ∷ 118 ∷ 93 ∷ 224 ∷ 144 ∷ 35 ∷ 98 ∷ 144 ∷ 197 ∷ 3 ∷ 41 ∷ 238 ∷ 149 ∷ 1 ∷ 175 ∷ 99 ∷ 183 ∷ 205 ∷ 44 ∷
    255 ∷ 38 ∷ 4 ∷ 6 ∷ 210 ∷ 82 ∷ 130 ∷ 0 ∷ 9 ∷ 12 ∷ 198 ∷ 236 ∷ 28 ∷ 146 ∷ 156 ∷ 37 ∷ 199 ∷ 39 ∷ 172 ∷ 201 ∷ 97 ∷ 201 ∷ 6 ∷ 107 ∷ 111 ∷ 145 ∷ 233 ∷ 175 ∷ 85 ∷ 182 ∷ 63 ∷ 236 ∷ 35 ∷ 93 ∷ 130 ∷ 55 ∷ 136 ∷ 102 ∷ 18 ∷ 33 ∷
    104 ∷ 144 ∷ 168 ∷ 89 ∷ 247 ∷ 24 ∷ 110 ∷ 229 ∷ 111 ∷ 62 ∷ 120 ∷ 97 ∷ 57 ∷ 234 ∷ 101 ∷ 61 ∷ 165 ∷ 123 ∷ 101 ∷ 235 ∷ 148 ∷ 17 ∷ 213 ∷ 64 ∷ 255 ∷ 70 ∷ 226 ∷ 134 ∷ 95 ∷ 138 ∷ 5 ∷ 154 ∷ 156 ∷ 199 ∷ 121 ∷ 224 ∷ 60 ∷ 70 ∷ 10 ∷ 156 ∷
    82 ∷ 222 ∷ 204 ∷ 100 ∷ 246 ∷ 160 ∷ 27 ∷ 136 ∷ 224 ∷ 218 ∷ 12 ∷ 36 ∷ 182 ∷ 100 ∷ 6 ∷ 196 ∷ 107 ∷ 187 ∷ 222 ∷ 249 ∷ 100 ∷ 110 ∷ 236 ∷ 26 ∷ 182 ∷ 117 ∷ 154 ∷ 118 ∷ 41 ∷ 43 ∷ 87 ∷ 121 ∷ 105 ∷ 40 ∷ 151 ∷ 235 ∷ 254 ∷ 221 ∷ 72 ∷ 195 ∷
    128 ∷ 28 ∷ 238 ∷ 94 ∷ 88 ∷ 36 ∷ 160 ∷ 91 ∷ 196 ∷ 121 ∷ 161 ∷ 132 ∷ 192 ∷ 13 ∷ 50 ∷ 224 ∷ 245 ∷ 65 ∷ 45 ∷ 185 ∷ 149 ∷ 83 ∷ 75 ∷ 97 ∷ 162 ∷ 10 ∷ 74 ∷ 141 ∷ 110 ∷ 8 ∷ 174 ∷ 105 ∷ 68 ∷ 96 ∷ 186 ∷ 53 ∷ 88 ∷ 34 ∷ 33 ∷ 28 ∷
    156 ∷ 91 ∷ 42 ∷ 7 ∷ 110 ∷ 147 ∷ 101 ∷ 118 ∷ 19 ∷ 164 ∷ 181 ∷ 181 ∷ 174 ∷ 19 ∷ 199 ∷ 108 ∷ 139 ∷ 185 ∷ 141 ∷ 35 ∷ 43 ∷ 39 ∷ 53 ∷ 42 ∷ 58 ∷ 7 ∷ 134 ∷ 34 ∷ 209 ∷ 126 ∷ 91 ∷ 230 ∷ 225 ∷ 159 ∷ 188 ∷ 73 ∷ 183 ∷ 203 ∷ 85 ∷ 175 ∷
    30 ∷ 205 ∷ 246 ∷ 234 ∷ 218 ∷ 214 ∷ 104 ∷ 197 ∷ 220 ∷ 67 ∷ 230 ∷ 40 ∷ 87 ∷ 160 ∷ 128 ∷ 247 ∷ 84 ∷ 136 ∷ 177 ∷ 37 ∷ 233 ∷ 96 ∷ 252 ∷ 189 ∷ 190 ∷ 142 ∷ 78 ∷ 60 ∷ 225 ∷ 234 ∷ 254 ∷ 96 ∷ 88 ∷ 99 ∷ 242 ∷ 120 ∷ 130 ∷ 78 ∷ 246 ∷ 104 ∷
    254 ∷ 104 ∷ 208 ∷ 25 ∷ 174 ∷ 249 ∷ 39 ∷ 37 ∷ 1 ∷ 149 ∷ 152 ∷ 162 ∷ 180 ∷ 251 ∷ 239 ∷ 225 ∷ 132 ∷ 27 ∷ 178 ∷ 199 ∷ 165 ∷ 178 ∷ 52 ∷ 152 ∷ 164 ∷ 154 ∷ 251 ∷ 131 ∷ 28 ∷ 68 ∷ 176 ∷ 187 ∷ 157 ∷ 43 ∷ 96 ∷ 21 ∷ 203 ∷ 9 ∷ 2 ∷ 29 ∷
    228 ∷ 92 ∷ 209 ∷ 184 ∷ 123 ∷ 81 ∷ 27 ∷ 173 ∷ 115 ∷ 94 ∷ 149 ∷ 178 ∷ 64 ∷ 170 ∷ 124 ∷ 207 ∷ 198 ∷ 58 ∷ 236 ∷ 40 ∷ 143 ∷ 141 ∷ 211 ∷ 229 ∷ 19 ∷ 199 ∷ 219 ∷ 130 ∷ 235 ∷ 226 ∷ 43 ∷ 6 ∷ 211 ∷ 164 ∷ 217 ∷ 42 ∷ 224 ∷ 254 ∷ 132 ∷ 104 ∷
    155 ∷ 169 ∷ 53 ∷ 112 ∷ 181 ∷ 175 ∷ 103 ∷ 67 ∷ 5 ∷ 150 ∷ 34 ∷ 235 ∷ 99 ∷ 43 ∷ 226 ∷ 112 ∷ 144 ∷ 13 ∷ 234 ∷ 96 ∷ 237 ∷ 205 ∷ 22 ∷ 164 ∷ 150 ∷ 103 ∷ 85 ∷ 59 ∷ 129 ∷ 223 ∷ 116 ∷ 10 ∷ 122 ∷ 158 ∷ 26 ∷ 68 ∷ 213 ∷ 129 ∷ 125 ∷ 141 ∷
    165 ∷ 100 ∷ 121 ∷ 67 ∷ 46 ∷ 58 ∷ 138 ∷ 93 ∷ 40 ∷ 77 ∷ 218 ∷ 155 ∷ 212 ∷ 234 ∷ 36 ∷ 116 ∷ 17 ∷ 246 ∷ 17 ∷ 122 ∷ 100 ∷ 144 ∷ 243 ∷ 104 ∷ 142 ∷ 23 ∷ 67 ∷ 123 ∷ 58 ∷ 208 ∷ 28 ∷ 75 ∷ 36 ∷ 92 ∷ 207 ∷ 24 ∷ 35 ∷ 168 ∷ 221 ∷ 14 ∷
    210 ∷ 170 ∷ 35 ∷ 150 ∷ 143 ∷ 50 ∷ 1 ∷ 8 ∷ 220 ∷ 103 ∷ 142 ∷ 179 ∷ 193 ∷ 154 ∷ 125 ∷ 182 ∷ 176 ∷ 27 ∷ 238 ∷ 121 ∷ 143 ∷ 88 ∷ 223 ∷ 199 ∷ 87 ∷ 223 ∷ 24 ∷ 175 ∷ 1 ∷ 61 ∷ 58 ∷ 127 ∷ 214 ∷ 251 ∷ 79 ∷ 70 ∷ 57 ∷ 2 ∷ 126 ∷ 90 ∷
    242 ∷ 244 ∷ 130 ∷ 237 ∷ 87 ∷ 23 ∷ 19 ∷ 78 ∷ 146 ∷ 108 ∷ 57 ∷ 189 ∷ 94 ∷ 246 ∷ 97 ∷ 220 ∷ 194 ∷ 37 ∷ 59 ∷ 73 ∷ 239 ∷ 51 ∷ 190 ∷ 198 ∷ 123 ∷ 168 ∷ 225 ∷ 200 ∷ 91 ∷ 72 ∷ 98 ∷ 156 ∷ 33 ∷ 212 ∷ 199 ∷ 30 ∷ 102 ∷ 90 ∷ 128 ∷ 222 ∷
    120 ∷ 58 ∷ 167 ∷ 181 ∷ 95 ∷ 161 ∷ 234 ∷ 91 ∷ 110 ∷ 71 ∷ 91 ∷ 249 ∷ 102 ∷ 196 ∷ 196 ∷ 182 ∷ 254 ∷ 72 ∷ 221 ∷ 26 ∷ 122 ∷ 231 ∷ 74 ∷ 30 ∷ 114 ∷ 39 ∷ 88 ∷ 238 ∷ 62 ∷ 190 ∷ 47 ∷ 237 ∷ 244 ∷ 86 ∷ 127 ∷ 58 ∷ 28 ∷ 174 ∷ 98 ∷ 249 ∷
    99 ∷ 118 ∷ 131 ∷ 118 ∷ 250 ∷ 239 ∷ 250 ∷ 255 ∷ 144 ∷ 212 ∷ 158 ∷ 56 ∷ 172 ∷ 102 ∷ 128 ∷ 79 ∷ 124 ∷ 59 ∷ 80 ∷ 132 ∷ 175 ∷ 0 ∷ 23 ∷ 120 ∷ 81 ∷ 100 ∷ 228 ∷ 243 ∷ 58 ∷ 210 ∷ 247 ∷ 110 ∷ 251 ∷ 12 ∷ 147 ∷ 197 ∷ 10 ∷ 104 ∷ 23 ∷ 67 ∷
    51 ∷ 185 ∷ 83 ∷ 45 ∷ 28 ∷ 46 ∷ 204 ∷ 178 ∷ 93 ∷ 7 ∷ 59 ∷ 243 ∷ 11 ∷ 2 ∷ 97 ∷ 136 ∷ 1 ∷ 33 ∷ 29 ∷ 210 ∷ 154 ∷ 155 ∷ 239 ∷ 233 ∷ 51 ∷ 20 ∷ 189 ∷ 119 ∷ 50 ∷ 217 ∷ 0 ∷ 133 ∷ 229 ∷ 159 ∷ 216 ∷ 106 ∷ 17 ∷ 137 ∷ 45 ∷ 237 ∷
    59 ∷ 58 ∷ 237 ∷ 106 ∷ 97 ∷ 121 ∷ 206 ∷ 0 ∷ 111 ∷ 53 ∷ 97 ∷ 249 ∷ 195 ∷ 10 ∷ 157 ∷ 244 ∷ 68 ∷ 7 ∷ 149 ∷ 88 ∷ 180 ∷ 94 ∷ 211 ∷ 86 ∷ 173 ∷ 116 ∷ 164 ∷ 34 ∷ 152 ∷ 132 ∷ 23 ∷ 64 ∷ 241 ∷ 26 ∷ 182 ∷ 26 ∷ 69 ∷ 6 ∷ 177 ∷ 36 ∷
    158 ∷ 197 ∷ 168 ∷ 34 ∷ 97 ∷ 53 ∷ 146 ∷ 249 ∷ 168 ∷ 81 ∷ 51 ∷ 107 ∷ 130 ∷ 128 ∷ 30 ∷ 143 ∷ 27 ∷ 177 ∷ 233 ∷ 121 ∷ 31 ∷ 130 ∷ 228 ∷ 114 ∷ 120 ∷ 45 ∷ 116 ∷ 140 ∷ 86 ∷ 32 ∷ 106 ∷ 65 ∷ 96 ∷ 20 ∷ 144 ∷ 129 ∷ 85 ∷ 209 ∷ 210 ∷ 220 ∷
    59 ∷ 116 ∷ 63 ∷ 89 ∷ 123 ∷ 198 ∷ 239 ∷ 105 ∷ 6 ∷ 114 ∷ 185 ∷ 227 ∷ []

  mosaicA : List (List ℕ)
  mosaicA =
    (8192 ∷ 8192 ∷ 8192 ∷ 8192 ∷ 8192 ∷ 8192 ∷ 8192 ∷ 8190 ∷ 8190 ∷ 8189 ∷ 8190 ∷ 8187 ∷ 8191 ∷ 8189 ∷ 8190 ∷ 8191 ∷ []) ∷
    (8192 ∷ 8192 ∷ 8191 ∷ 8192 ∷ 8192 ∷ 8193 ∷ 8192 ∷ 8192 ∷ 8193 ∷ 8192 ∷ 8193 ∷ 8192 ∷ 8193 ∷ 8192 ∷ 8193 ∷ 8192 ∷ []) ∷
    (8192 ∷ 8192 ∷ 8190 ∷ 8189 ∷ 8189 ∷ 8190 ∷ 8189 ∷ 8188 ∷ 8189 ∷ 8187 ∷ 8187 ∷ 8185 ∷ 8188 ∷ 8185 ∷ 8187 ∷ 8184 ∷ []) ∷
    (8193 ∷ 8192 ∷ 8192 ∷ 8193 ∷ 8191 ∷ 8193 ∷ 8188 ∷ 8192 ∷ 8187 ∷ 8192 ∷ 8187 ∷ 8193 ∷ 8187 ∷ 8195 ∷ 8186 ∷ 8195 ∷ []) ∷
    (8192 ∷ 8194 ∷ 8189 ∷ 8189 ∷ 8189 ∷ 8191 ∷ 8189 ∷ 8189 ∷ 8187 ∷ 8185 ∷ 8188 ∷ 8186 ∷ 8189 ∷ 8187 ∷ 8191 ∷ 8185 ∷ []) ∷
    (8193 ∷ 8191 ∷ 8192 ∷ 8192 ∷ 8191 ∷ 8191 ∷ 8186 ∷ 8191 ∷ 8187 ∷ 8191 ∷ 8187 ∷ 8191 ∷ 8186 ∷ 8194 ∷ 8185 ∷ 8194 ∷ []) ∷
    (8190 ∷ 8196 ∷ 8188 ∷ 8193 ∷ 8187 ∷ 8192 ∷ 8187 ∷ 8191 ∷ 8184 ∷ 8191 ∷ 8182 ∷ 8188 ∷ 8182 ∷ 8186 ∷ 8184 ∷ 8190 ∷ []) ∷
    (8192 ∷ 8191 ∷ 8190 ∷ 8192 ∷ 8186 ∷ 8190 ∷ 8185 ∷ 8190 ∷ 8190 ∷ 8188 ∷ 8188 ∷ 8188 ∷ 8184 ∷ 8191 ∷ 8182 ∷ 8191 ∷ []) ∷
    (8191 ∷ 8201 ∷ 8189 ∷ 8201 ∷ 8186 ∷ 8205 ∷ 8185 ∷ 8208 ∷ 8183 ∷ 8207 ∷ 8183 ∷ 8211 ∷ 8182 ∷ 8211 ∷ 8183 ∷ 8212 ∷ []) ∷
    (8197 ∷ 8191 ∷ 8195 ∷ 8192 ∷ 8192 ∷ 8190 ∷ 8185 ∷ 8190 ∷ 8191 ∷ 8188 ∷ 8190 ∷ 8187 ∷ 8184 ∷ 8190 ∷ 8183 ∷ 8190 ∷ []) ∷
    (8193 ∷ 8199 ∷ 8188 ∷ 8199 ∷ 8187 ∷ 8203 ∷ 8186 ∷ 8206 ∷ 8186 ∷ 8207 ∷ 8184 ∷ 8211 ∷ 8181 ∷ 8212 ∷ 8181 ∷ 8211 ∷ []) ∷
    (8188 ∷ 8190 ∷ 8186 ∷ 8190 ∷ 8185 ∷ 8190 ∷ 8184 ∷ 8190 ∷ 8191 ∷ 8187 ∷ 8184 ∷ 8188 ∷ 8185 ∷ 8191 ∷ 8182 ∷ 8189 ∷ []) ∷
    (8193 ∷ 8199 ∷ 8187 ∷ 8199 ∷ 8187 ∷ 8199 ∷ 8185 ∷ 8205 ∷ 8185 ∷ 8206 ∷ 8184 ∷ 8205 ∷ 8182 ∷ 8207 ∷ 8183 ∷ 8208 ∷ []) ∷
    (8187 ∷ 8193 ∷ 8193 ∷ 8193 ∷ 8191 ∷ 8188 ∷ 8190 ∷ 8185 ∷ 8189 ∷ 8179 ∷ 8181 ∷ 8187 ∷ 8182 ∷ 8191 ∷ 8183 ∷ 8191 ∷ []) ∷
    (8192 ∷ 8200 ∷ 8183 ∷ 8199 ∷ 8178 ∷ 8199 ∷ 8174 ∷ 8205 ∷ 8174 ∷ 8208 ∷ 8174 ∷ 8209 ∷ 8172 ∷ 8207 ∷ 8173 ∷ 8208 ∷ []) ∷
    (8175 ∷ 8193 ∷ 8177 ∷ 8192 ∷ 8169 ∷ 8190 ∷ 8170 ∷ 8186 ∷ 8171 ∷ 8168 ∷ 8171 ∷ 8177 ∷ 8175 ∷ 8188 ∷ 8175 ∷ 8181 ∷ []) ∷ []

  mosaicB : List (List ℕ)
  mosaicB =
    (8196 ∷ 8192 ∷ 8188 ∷ 8190 ∷ 8187 ∷ 8195 ∷ 8181 ∷ 8194 ∷ 8181 ∷ 8193 ∷ 8179 ∷ 8181 ∷ 8178 ∷ 8188 ∷ 8178 ∷ 8188 ∷ []) ∷
    (8201 ∷ 8193 ∷ 8198 ∷ 8178 ∷ 8202 ∷ 8184 ∷ 8188 ∷ 8195 ∷ 8175 ∷ 8194 ∷ 8184 ∷ 8207 ∷ 8194 ∷ 8199 ∷ 8197 ∷ 8187 ∷ []) ∷
    (8194 ∷ 8194 ∷ 8190 ∷ 8183 ∷ 8190 ∷ 8185 ∷ 8185 ∷ 8187 ∷ 8187 ∷ 8194 ∷ 8187 ∷ 8181 ∷ 8186 ∷ 8187 ∷ 8186 ∷ 8190 ∷ []) ∷
    (8195 ∷ 8181 ∷ 8187 ∷ 8189 ∷ 8186 ∷ 8197 ∷ 8198 ∷ 8193 ∷ 8210 ∷ 8209 ∷ 8200 ∷ 8191 ∷ 8191 ∷ 8203 ∷ 8191 ∷ 8218 ∷ []) ∷
    (8192 ∷ 8193 ∷ 8194 ∷ 8195 ∷ 8195 ∷ 8193 ∷ 8194 ∷ 8188 ∷ 8198 ∷ 8194 ∷ 8196 ∷ 8190 ∷ 8196 ∷ 8185 ∷ 8196 ∷ 8191 ∷ []) ∷
    (8201 ∷ 8188 ∷ 8195 ∷ 8182 ∷ 8195 ∷ 8188 ∷ 8185 ∷ 8191 ∷ 8173 ∷ 8199 ∷ 8180 ∷ 8200 ∷ 8189 ∷ 8200 ∷ 8186 ∷ 8193 ∷ []) ∷
    (8195 ∷ 8195 ∷ 8193 ∷ 8185 ∷ 8194 ∷ 8188 ∷ 8188 ∷ 8187 ∷ 8191 ∷ 8193 ∷ 8188 ∷ 8200 ∷ 8189 ∷ 8196 ∷ 8192 ∷ 8205 ∷ []) ∷
    (8168 ∷ 8191 ∷ 8179 ∷ 8181 ∷ 8193 ∷ 8192 ∷ 8196 ∷ 8191 ∷ 8205 ∷ 8203 ∷ 8197 ∷ 8195 ∷ 8188 ∷ 8200 ∷ 8185 ∷ 8203 ∷ []) ∷
    (8200 ∷ 8203 ∷ 8196 ∷ 8194 ∷ 8192 ∷ 8192 ∷ 8185 ∷ 8193 ∷ 8186 ∷ 8195 ∷ 8185 ∷ 8192 ∷ 8183 ∷ 8189 ∷ 8186 ∷ 8202 ∷ []) ∷
    (8196 ∷ 8186 ∷ 8193 ∷ 8191 ∷ 8189 ∷ 8191 ∷ 8184 ∷ 8196 ∷ 8178 ∷ 8203 ∷ 8180 ∷ 8197 ∷ 8190 ∷ 8200 ∷ 8187 ∷ 8206 ∷ []) ∷
    (8192 ∷ 8193 ∷ 8191 ∷ 8181 ∷ 8191 ∷ 8188 ∷ 8189 ∷ 8193 ∷ 8185 ∷ 8192 ∷ 8183 ∷ 8189 ∷ 8187 ∷ 8189 ∷ 8186 ∷ 8203 ∷ []) ∷
    (8193 ∷ 8176 ∷ 8191 ∷ 8187 ∷ 8188 ∷ 8195 ∷ 8187 ∷ 8178 ∷ 8188 ∷ 8193 ∷ 8186 ∷ 8206 ∷ 8191 ∷ 8192 ∷ 8192 ∷ 8190 ∷ []) ∷
    (8187 ∷ 8200 ∷ 8185 ∷ 8191 ∷ 8183 ∷ 8193 ∷ 8196 ∷ 8198 ∷ 8197 ∷ 8188 ∷ 8192 ∷ 8195 ∷ 8193 ∷ 8186 ∷ 8188 ∷ 8210 ∷ []) ∷
    (8191 ∷ 8187 ∷ 8189 ∷ 8189 ∷ 8187 ∷ 8192 ∷ 8184 ∷ 8201 ∷ 8186 ∷ 8205 ∷ 8186 ∷ 8195 ∷ 8193 ∷ 8202 ∷ 8197 ∷ 8201 ∷ []) ∷
    (8186 ∷ 8195 ∷ 8184 ∷ 8189 ∷ 8182 ∷ 8194 ∷ 8193 ∷ 8197 ∷ 8192 ∷ 8195 ∷ 8189 ∷ 8191 ∷ 8192 ∷ 8181 ∷ 8186 ∷ 8210 ∷ []) ∷
    (8189 ∷ 8182 ∷ 8190 ∷ 8188 ∷ 8186 ∷ 8196 ∷ 8186 ∷ 8204 ∷ 8192 ∷ 8200 ∷ 8174 ∷ 8206 ∷ 8164 ∷ 8197 ∷ 8165 ∷ 8180 ∷ []) ∷ []

sensor-example-A : decodeSensor (image 256 16 16 16 16 14 0 0 108) sampleA ≡ just mosaicA
sensor-example-A = refl

sensor-example-B : decodeSensor (image 512 16 16 16 16 14 3 3 868) sampleB ≡ just mosaicB
sensor-example-B = refl

-- 9.3  Areas and levels (metadata).
--
-- The CDI1 box (child of the sample entry of the sensor data) holds
-- "areas". Layout of its content: u64 length (0x38), the four letters
-- `IAD1`, then 16-bit big-endian numbers starting at byte 12:
--   words 0..3   the sensor array: left, top, width, height (the mosaic)
--   words 4..7   not used here
--   words 8..11  the default picture area:      left, top, right, bottom
--   words 12..15 the dark area at the left:     left, top, right, bottom
--   words 16..19 the dark area at the top:      left, top, right, bottom
--   words 20..23 the active area (light-sensitive pixels): left, top, right, bottom
-- All "right" and "bottom" are INCLUSIVE sample coordinates in the mosaic
-- (the 6720 × 4480 picture of the EOS R is left 156, top 58, right 6875,
-- bottom 4537). The default picture area is the one the camera's own
-- JPEG shows; the mosaic keeps the borders, and a reader that wants the
-- picture crops to it (keep the cell phase: left and top are even in all
-- sample files; UNVERIFIED for odd values).

record Area : Set where
  constructor area
  field
    aLeft aTop aRight aBottom : ℕ
open Area

areaAt : List ℕ → ℕ → Area
areaAt b w = area (be16 b (12 + 2 * w)) (be16 b (12 + 2 * w + 2)) (be16 b (12 + 2 * w + 4)) (be16 b (12 + 2 * w + 6))

defaultArea activeArea : List ℕ → Area
defaultArea b = areaAt b 8
activeArea  b = areaAt b 20

-- The EOS R sample's CDI1 content (60 bytes).
private
  cdi1EosR : List ℕ
  cdi1EosR = 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 56 ∷ 73 ∷ 65 ∷ 68 ∷ 49 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 26 ∷ 232 ∷ 17 ∷ 194 ∷ 0 ∷ 1 ∷ 0 ∷ 2 ∷ 0 ∷ 1 ∷ 0 ∷ 0 ∷ 0 ∷ 156 ∷ 0 ∷ 58 ∷ 26 ∷ 219 ∷ 17 ∷ 185 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 0 ∷ 143 ∷ 17 ∷ 193 ∷ 0 ∷ 144 ∷ 0 ∷ 0 ∷ 26 ∷ 231 ∷ 0 ∷ 45 ∷ 0 ∷ 144 ∷ 0 ∷ 46 ∷ 26 ∷ 231 ∷ 17 ∷ 193 ∷ []

cdi1-example :
  (defaultArea cdi1EosR ≡ area 156 58 6875 4537) × (activeArea cdi1EosR ≡ area 144 46 6887 4545)
cdi1-example = refl , refl

-- Black level. It is not in the image data. It is in the camera's maker
-- note, in the timed-metadata track (sample entry `CTMD`, first sample):
--   the sample is a sequence of records; a record is
--     u32 length (little-endian, counting itself), u16 type, 6 bytes, then its content;
--   records of type 7, 8 and 9 hold, from byte 12 on, items
--     u32 length (little-endian, counting itself), u32 tag, then the value;
--   an item with tag 0x927C is a little-endian TIFF stream (`II`, 42,
--     first directory at offset 8; offsets count from the start of the
--     item's value) whose directory is the maker note: a directory entry
--     is 12 bytes (tag, type, count, value-or-offset, all little-endian);
--   the entry with tag 0x4001 (type 3, count n = 1770 … 4528) is the
--     "color data": n 16-bit little-endian words.
-- (Older maker notes of the camera's "CMT3" box do not hold it for these cameras.)
-- In that word array:
--   · the four black levels come at word `blackWord n s` (n = count,
--     s = word 0 of the array, the sub-version): in the order R, G₁, G₂, B;
--   · the two white levels (normal, then specular) are the two words after them.
-- The black level of the mosaic is per color; a reader may average them.
-- The white level of the data itself is 2^bitDepth − 1 (16383); the
-- "normal" and "specular" white levels are the camera's own exposure
-- references and lie lower (12735 and 14008 on the EOS R).
--
-- `blackWord` is known (the numbers were read from the sample files, which
-- also confirm the positions) for the counts 1816, 1824, 3656, 3778, 3973
-- and 4528. UNVERIFIED but by analogy the same family: 1770, 1820, 2024 and
-- 1890, and sub-versions 65 and 66 of count 3778. Any other count:
-- no black level (the reader decides; the dark areas of §9.3 are
-- the natural alternative).
blackWord : ℕ → ℕ → Maybe ℕ
blackWord n s =
  if (n ≡ᵇ 1816) ∨ (n ≡ᵇ 1820) ∨ (n ≡ᵇ 1824) then just 792
  else (if (n ≡ᵇ 1770) ∨ (n ≡ᵇ 2024) ∨ (n ≡ᵇ 3656) then just 806
  else (if n ≡ᵇ 3973 then just 636
  else (if n ≡ᵇ 3778 then (if (s ≡ᵇ 65) ∨ (s ≡ᵇ 66) then just 656 else just 636)
  else (if (n ≡ᵇ 1890) ∨ (n ≡ᵇ 4528) then just 656
  else nothing))))

blackLevels : List ℕ → Maybe (List ℕ)
blackLevels words = blackWord (length words) (indexℕ words 0) >>= λ o → just (take 4 (drop o words))

blackExample :
  blackLevels (4 ∷ replicate 791 0 ++ (511 ∷ 510 ∷ 511 ∷ 510 ∷ 12735 ∷ 14008 ∷ replicate 1026 0))
  ≡ just (511 ∷ 510 ∷ 511 ∷ 510 ∷ [])
blackExample = refl

------------------------------------------------------------------------
-- 11  What is refused, what is not covered.
--
-- A reader following this module decodes the sensor data of a CR3 file
-- when ALL of the following hold, and otherwise reports that the file is
-- not supported (and must not guess):
--   · the file is an ISO base media file whose first box is `ftyp` of brand `crx `;
--   · a track has a CMP1 header accepted by `parseCmp1` (§2.1);
--   · the sample header parses (`parseSampleHeader`): every sign, size,
--     running number and zero field has the value stated in §3;
--   · no plane header has nonzero rounding bits;
--   · each quantization index of the old style (adaptive or not) stays in 0..35, so
--     that `oldMultiplier` is defined; each quantization-map index is ≥ 0;
--   · no bit stream runs out of bits; no run exceeds its line;
--   · a tile with wavelet levels in a version-0x200 file has a quantization
--     map, or has old-style subband headers (otherwise the multiplier
--     would be 0);
--   · the data lies inside the sample (the sums of §3 stay within the sample).
-- Not covered by this module (the file is refused, or the reader may
-- decide): coding types 1 and 3 (other camera families; the header's
-- high nibble of byte 26), one-plane 8-bit data, more than one frame in
-- a track, "rounding bits", and multi-tile files of version 0x200 with
-- wavelets, and files with 1 or 2 wavelet levels (no sample was available: the rule for the extra rows and
-- columns of §7.3 is as it was found and is UNVERIFIED there).
--
-- Verified by decoding (every mosaic sample equal to an independent
-- reader): versions 0x100 and 0x200; levels 0 and 3; one tile and two
-- tile columns; "plain" and "predicted" line codes with runs; old-style
-- subband headers with q = 4, 16, 22, 26, 32; new-style headers with
-- quantization maps; dual pixel files (first RAW track).
