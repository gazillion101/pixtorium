{-# OPTIONS --safe #-}
-- The layer stack, exhaustively: every layer command, on every kind of
-- layer. Requirements: docs/requirements/layers.md (ids L-n cited below).
--
-- Decided by the product owner: "copy Photoshop" (2026-10-08); readings
-- that are ours are marked (ours) and were confirmed on 2026-10-09. Each layer is known by an identity
-- number and has a kind, a mask (present or not), an opacity and a blend
-- mode. Pixel values, mask values and text content are not modeled: an
-- event that edits them carries a Bool saying whether they differ
-- afterwards, which decides whether it is a history step (L-3).
module Layers where

open import Data.Bool.Base using (Bool; true; false; not; _∧_; _∨_; if_then_else_)
open import Data.List.Base using (List; []; _∷_; length; map; take; drop; _++_)
open import Data.Nat.Base using (ℕ; zero; suc; _+_; _∸_; _⊓_; _≡ᵇ_; _<ᵇ_)
open import Data.Product.Base using (_×_; _,_; proj₁; proj₂)
open import Relation.Binary.PropositionalEquality using (_≡_; refl; cong; sym)

------------------------------------------------------------------------
-- The model.

data Kind : Set where
  pixels     : Kind
  text       : Kind   -- pixels rendered from editable text (L-50)
  adjustment : Kind   -- an operation applied to everything below (L-30)
  group      : Kind   -- a folder of the layers directly below it (L-100)

-- Photoshop's blend modes, in its menu order.
data Blend : Set where
  normal darken multiply color-burn lighten screen color-dodge add : Blend
  overlay soft-light hard-light difference exclusion subtract : Blend
  hue saturation color luminosity : Blend
  pass-through : Blend   -- L-100: groups only (Photoshop's default for them)
  linear-light : Blend   -- L-22: after the others so that their numbers stay
  linear-burn darker-color lighter-color vivid-light pin-light hard-mix divide : Blend
                         -- L-22: Photoshop's other modes (#596), after those

blendIndex : Blend → ℕ
blendIndex normal      = 0
blendIndex darken      = 1
blendIndex multiply    = 2
blendIndex color-burn  = 3
blendIndex lighten     = 4
blendIndex screen      = 5
blendIndex color-dodge = 6
blendIndex add         = 7
blendIndex overlay     = 8
blendIndex soft-light  = 9
blendIndex hard-light  = 10
blendIndex difference  = 11
blendIndex exclusion   = 12
blendIndex subtract    = 13
blendIndex hue         = 14
blendIndex saturation  = 15
blendIndex color       = 16
blendIndex luminosity  = 17
blendIndex pass-through = 18
blendIndex linear-light = 19
blendIndex linear-burn = 20
blendIndex darker-color = 21
blendIndex lighter-color = 22
blendIndex vivid-light = 23
blendIndex pin-light = 24
blendIndex hard-mix = 25
blendIndex divide = 26

-- L-18: Photoshop's four layer locks, any together. Transparency
-- keeps edits to the opaque pixels (their coverage is not modeled, so it
-- refuses nothing here); image pixels refuses edits of the pixels;
-- position refuses moving them; all refuses every change but the
-- layer's name, its visibility and its place in the stack.
data LockKind : Set where
  lock-alpha lock-pixels lock-position lock-all : LockKind

record Locks : Set where
  constructor locks
  field
    alpha    : Bool
    image    : Bool
    position : Bool
    all      : Bool

unlocked : Locks
unlocked = locks false false false false

-- L-110, L-120: how much a pixel layer holds per channel: 8 bits, 16 bits,
-- or floating-point light (half floats, beyond white).
data Bits : Set where
  b8 b16 b32 : Bits

-- The more of two (what merging and flattening carry, L-113, L-123).
_⊔ᵇ_ : Bits → Bits → Bits
b32 ⊔ᵇ _   = b32
_   ⊔ᵇ b32 = b32
b16 ⊔ᵇ _   = b16
_   ⊔ᵇ b16 = b16
b8  ⊔ᵇ b8  = b8

sameBits : Bits → Bits → Bool
sameBits b8  b8  = true
sameBits b16 b16 = true
sameBits b32 b32 = true
sameBits _   _   = false

record Layer : Set where
  constructor layer
  field
    ident   : ℕ
    visible : Bool
    kind    : Kind
    masked  : Bool
    opacity : ℕ      -- 0..100 %
    blend   : Blend
    lock    : Locks
    clipped : Bool   -- L-19: clipped to the nearest unclipped sibling below (its base)
    depth   : ℕ      -- L-100: how many groups it is inside (0: none)
    expanded : Bool  -- L-102: a group's contents shown in Layers (true for others)
    bits    : Bits   -- L-110, L-120: a pixel layer's samples (b8 for other kinds)
    styles  : ℕ      -- L-130: how many layer styles it has (0 to maxStyles; none on adjustment layers)

open Layer public

-- L-130: one style of each of nine kinds (drop shadow, inner shadow, satin, outer
-- glow, inner glow, bevel and emboss, stroke, color overlay, gradient
-- overlay) at most.
maxStyles : ℕ
maxStyles = 9

-- A layer as commands create it: visible, 100 %, Normal, unlocked, not
-- clipped, in no group.
made : ℕ → Kind → Bool → Layer
made n k m = layer n true k m 100 normal unlocked false 0 true b8 0

-- L-61 (move-tool.md M-8 to M-13): what a transform does to the shape
-- of the content. A move alone, or a proportional scale (with a move),
-- keeps a text layer editable; a turn or a free scale (or a flip) does
-- not. The image-pixels lock allows a move alone.
data Shape : Set where
  moved  : Shape   -- a move only
  scaled : Shape   -- a proportional scale, with or without a move
  turned : Shape   -- a turn, a free scale or a flip

keepsText : Shape → Bool
keepsText moved  = true
keepsText scaled = true
keepsText turned = false

isMove : Shape → Bool
isMove moved = true
isMove _     = false

-- `layers`: bottom to top, never empty. `active`: position from the
-- bottom. `next`: the identity for the next new layer.
record Stack : Set where
  constructor stack
  field
    layers : List Layer
    active : ℕ
    next   : ℕ

open Stack public

-- L-1: a new image has one pixel layer (Photoshop's Background).
fresh : Stack
fresh = stack (made 0 pixels false ∷ []) 0 1

data Event : Set where
  new-layer      : Event                 -- L-10
  duplicate      : Event                 -- L-11
  delete         : Event                 -- L-12
  move-up        : Event                 -- L-13
  move-down      : Event                 -- L-13
  move-to        : ℕ → Event             -- L-13: a dragged active layer, to a position
  merge-down     : Event                 -- L-14
  flatten        : Event                 -- L-15
  select         : ℕ → Event             -- L-16
  toggle         : ℕ → Event             -- L-17
  rename         : Bool → Event          -- L-20: the new name differs
  set-opacity    : ℕ → Event             -- L-21
  set-blend      : Blend → Event         -- L-22
  add-adjustment : Bool → Event          -- L-30: with a selection
  set-adjustment : Bool → Event          -- L-31: the parameters differ
  add-look       : ℕ → Bool → Event      -- L-32: adjustments, with a selection
  add-mask       : Event                 -- L-40
  delete-mask    : Event                 -- L-41
  invert-mask    : Event                 -- L-42
  refine-mask    : Bool → Event          -- L-43: the mask's content differs (refined or painted)
  new-text       : Event                 -- L-50
  set-text       : Bool → Event          -- L-51: the text differs
  offset         : Bool → Event          -- L-60: the move is not (0, 0)
  transform      : Shape → Bool → Event  -- L-61: what kind of transform; anything differs
  edit-pixels    : Bool → Event          -- L-70: the pixels differ
  match-below    : Bool → Event          -- L-71: the pixels differ
  geometry       : Bool → Event          -- L-80: anything differs
  generate       : Event                 -- L-90: a generated picture, masked
  lock-toggle    : LockKind → Event      -- L-18: one lock of the active layer on or off
  clip-toggle    : Event                 -- L-19: Create / Release clipping mask on the active layer
  group-layer    : Event                 -- L-100: Group (Ctrl+G) the active layer or group
  ungroup        : Event                 -- L-101: Ungroup (Shift+Ctrl+G), or Delete › group only
  fold           : ℕ → Event             -- L-102: a group at a position opened or closed in Layers
  set-bits       : Bits → Event          -- L-114, L-121: Image › Mode: every pixel layer 8, 16 or 32 bits
  add-style      : Event                 -- L-131: one more layer style on the active layer
  edit-style     : Bool → Event          -- L-132: a style's settings differ afterwards
  remove-style   : Event                 -- L-133: one fewer
  clear-styles   : Event                 -- L-134: none left
  paste-styles   : ℕ → Bool → Event      -- L-135: the copied layer's n styles; its settings differ from the layer's

-- L-130: the kinds of layer that can have styles.
styleable : Kind → Bool
styleable adjustment = false
styleable _          = true

-- L-4: selecting and showing/hiding are not history steps.
isStep : Event → Bool
isStep (select _) = false
isStep (toggle _) = false
isStep (lock-toggle _) = false   -- (ours) a lock is no History step: Undo never unlocks
isStep (fold _) = false          -- L-102: opening a group in Layers is no step
isStep _          = true

------------------------------------------------------------------------
-- List helpers, positions counted from the bottom.

insertAbove : ℕ → Layer → List Layer → List Layer
insertAbove _       l []       = l ∷ []
insertAbove zero    l (x ∷ xs) = x ∷ l ∷ xs
insertAbove (suc n) l (x ∷ xs) = x ∷ insertAbove n l xs

at : ℕ → List Layer → List Layer   -- the layer at a position, as a list of 0 or 1
at _       []       = []
at zero    (x ∷ _)  = x ∷ []
at (suc n) (_ ∷ xs) = at n xs

insertAt : ℕ → Layer → List Layer → List Layer   -- past the end: on top
insertAt zero    l xs       = l ∷ xs
insertAt (suc n) l []       = l ∷ []
insertAt (suc n) l (x ∷ xs) = x ∷ insertAt n l xs

removeAt : ℕ → List Layer → List Layer
removeAt _       []       = []
removeAt zero    (_ ∷ xs) = xs
removeAt (suc n) (x ∷ xs) = x ∷ removeAt n xs

-- Swap the layer at n with the one above it (no change at the top).
swapUp : ℕ → List Layer → List Layer
swapUp _       []           = []
swapUp _       (x ∷ [])     = x ∷ []
swapUp zero    (x ∷ y ∷ xs) = y ∷ x ∷ xs
swapUp (suc n) (x ∷ y ∷ xs) = x ∷ swapUp n (y ∷ xs)

mapAt : ℕ → (Layer → Layer) → List Layer → List Layer
mapAt _       f []       = []
mapAt zero    f (x ∷ xs) = f x ∷ xs
mapAt (suc n) f (x ∷ xs) = x ∷ mapAt n f xs

-- n < length xs, as a Bool.
inside : ℕ → List Layer → Bool
inside _       []       = false
inside zero    (_ ∷ _)  = true
inside (suc n) (_ ∷ xs) = inside n xs

-- The active layer is the top one: n + 1 = length xs.
isTop : ℕ → List Layer → Bool
isTop _       []           = false
isTop zero    (_ ∷ [])     = true
isTop zero    (_ ∷ _ ∷ _)  = false
isTop (suc n) (_ ∷ xs)     = isTop n xs

isPixels : Kind → Bool
isPixels pixels = true
isPixels _      = false

isText : Kind → Bool
isText text = true
isText _    = false

isAdjustment : Kind → Bool
isAdjustment adjustment = true
isAdjustment _          = false

isGroup : Kind → Bool
isGroup group = true
isGroup _     = false

isPassThrough : Blend → Bool
isPassThrough pass-through = true
isPassThrough _            = false

------------------------------------------------------------------------
-- L-100: groups as an outline. A group's contents are the layers directly
-- below its entry that are deeper than it; every rule keeps that shape
-- (a layer deeper than the one above it sits right under a group).

depthAt : ℕ → List Layer → ℕ
depthAt _       []       = 0
depthAt zero    (x ∷ _)  = depth x
depthAt (suc n) (_ ∷ xs) = depthAt n xs

groupAt : ℕ → List Layer → Bool
groupAt _       []       = false
groupAt zero    (x ∷ _)  = isGroup (kind x)
groupAt (suc n) (_ ∷ xs) = groupAt n xs

expandedAt : ℕ → List Layer → Bool
expandedAt _       []       = false
expandedAt zero    (x ∷ _)  = expanded x
expandedAt (suc n) (_ ∷ xs) = expandedAt n xs

-- The lowest position of the run of layers deeper than d ending just
-- below position a.
low : ℕ → ℕ → List Layer → ℕ
low d zero    ls = zero
low d (suc k) ls = if d <ᵇ depthAt k ls then low d k ls else suc k

-- The bottom of the unit topped at position a: a group with its contents,
-- or a layer alone.
start : ℕ → List Layer → ℕ
start zero    _  = zero
start (suc a) ls = if groupAt (suc a) ls then low (depthAt (suc a) ls) (suc a) ls else suc a

-- The unit topped at a, bottom to top.
unitOf : ℕ → List Layer → List Layer
unitOf a ls = take (suc a ∸ start a ls) (drop (start a ls) ls)

deeper : List Layer → List Layer
deeper = map (λ l → record l { depth = suc (depth l) })

shallower : List Layer → List Layer
shallower = map (λ l → record l { depth = depth l ∸ 1 })

-- A unit whose top was at depth d moved to depth e.
moveDepth : ℕ → ℕ → List Layer → List Layer
moveDepth d e = map (λ l → record l { depth = (depth l ∸ d) + e })

-- New identities n, n + 1, ... in order (a duplicated group's layers).
renumber : ℕ → List Layer → List Layer
renumber _ []       = []
renumber n (x ∷ xs) = record x { ident = n } ∷ renumber (suc n) xs

-- The first position at or above k no deeper than d (above a sibling
-- group's contents, its entry).
upTo : ℕ → ℕ → List Layer → ℕ
upTo d k ls = go k (drop k ls)
  where
  go : ℕ → List Layer → ℕ
  go i []       = i
  go i (x ∷ xs) = if depth x <ᵇ suc d then i else go (suc i) xs

-- L-60: what moving shifts: pixels or text, or a mask (an adjustment
-- layer or a group has only its mask of its own).
movable : Layer → Bool
movable l = (not (isAdjustment (kind l)) ∧ not (isGroup (kind l))) ∨ masked l

anyMovable : List Layer → Bool
anyMovable []       = false
anyMovable (x ∷ xs) = movable x ∨ anyMovable xs

-- L-19 with groups: the unit topped at a has a sibling below it.
hasLower : ℕ → List Layer → Bool
hasLower a ls with start a ls
... | zero  = false
... | suc b = depthAt b ls ≡ᵇ depthAt a ls

-- L-19: a unit with no sibling below is never clipped (every position).
tidy : List Layer → List Layer
tidy ls = go 0 ls
  where
  go : ℕ → List Layer → List Layer
  go _ []       = []
  go i (x ∷ xs) = record x { clipped = clipped x ∧ hasLower i ls } ∷ go (suc i) xs

-- L-18 with groups: the locks of every group a layer is inside.
orLocks : Locks → Locks → Locks
orLocks x y = locks (Locks.alpha x ∨ Locks.alpha y) (Locks.image x ∨ Locks.image y)
  (Locks.position x ∨ Locks.position y) (Locks.all x ∨ Locks.all y)

inherited : ℕ → List Layer → Locks
inherited a ls = go (depthAt a ls) (drop (suc a) ls)
  where
  go : ℕ → List Layer → Locks
  go _ []       = unlocked
  go d (y ∷ ys) = if depth y <ᵇ d then orLocks (lock y) (go (depth y) ys) else go d ys

-- L-52: a text layer whose pixels change becomes a pixel layer.
rasterize : Layer → Layer
rasterize l = record l { kind = if isText (kind l) then pixels else kind l }

-- L-18: which locks refuse what.
pixelsLocked : Layer → Bool
pixelsLocked l = Locks.image (lock l) ∨ Locks.all (lock l)

positionLocked : Layer → Bool
positionLocked l = Locks.position (lock l) ∨ Locks.all (lock l)

allLocked : Layer → Bool
allLocked l = Locks.all (lock l)

anyLock : Layer → Bool
anyLock l = Locks.alpha (lock l) ∨ Locks.image (lock l) ∨ Locks.position (lock l) ∨ Locks.all (lock l)

-- L-18: a lock turned over; transparency and image pixels exist for pixel
-- layers only (Photoshop offers only position and all on type and
-- adjustment layers).
toggleLock : LockKind → Layer → Layer
toggleLock lock-alpha    l = if isPixels (kind l) ∨ isGroup (kind l) then record l { lock = record (lock l) { alpha = not (Locks.alpha (lock l)) } } else l
toggleLock lock-pixels   l = if isPixels (kind l) ∨ isGroup (kind l) then record l { lock = record (lock l) { image = not (Locks.image (lock l)) } } else l
toggleLock lock-position l = record l { lock = record (lock l) { position = not (Locks.position (lock l)) } }
toggleLock lock-all      l = record l { lock = record (lock l) { all = not (Locks.all (lock l)) } }

-- A single layer that flattening would not change (L-15).
plain : Layer → Bool
plain l = visible l ∧ isPixels (kind l) ∧ not (masked l) ∧ (opacity l ≡ᵇ 100) ∧ (blendIndex (blend l) ≡ᵇ 0)

-- L-19: is the layer at a position clipped? (none there: no)
clippedAt : ℕ → List Layer → Bool
clippedAt _       []       = false
clippedAt zero    (x ∷ _)  = clipped x
clippedAt (suc n) (_ ∷ xs) = clippedAt n xs

-- L-113, L-123: the most any of the layers holds (what merging and
-- flattening carry)
maxBits : List Layer → Bits
maxBits []       = b8
maxBits (x ∷ xs) = bits x ⊔ᵇ maxBits xs

-- L-113: what the layer at a position holds (none there: 8 bits)
bitsAt : ℕ → List Layer → Bits
bitsAt _       []       = b8
bitsAt zero    (x ∷ _)  = bits x
bitsAt (suc n) (_ ∷ xs) = bitsAt n xs

-- L-19 (owner, 2026-10-19): a layer made inside a clipping group (the
-- active layer, or the sibling above it, is clipped) joins it.
inGroup : ℕ → List Layer → Bool
inGroup a ls = clippedAt a ls ∨ (clippedAt (suc a) ls ∧ (depthAt (suc a) ls ≡ᵇ depthAt a ls))

-- L-19 (owner, 2026-10-19): the layers clipped directly above position a
-- on its level (its clipping group) released, when the layer at a is a
-- base.
releaseAbove : ℕ → List Layer → List Layer
releaseAbove a ls = go (suc a) ls
  where
  d : ℕ
  d = depthAt a ls
  run : List Layer → List Layer
  run []       = []
  run (x ∷ xs) = if clipped x ∧ (depth x ≡ᵇ d) then record x { clipped = false } ∷ run xs else x ∷ xs
  go : ℕ → List Layer → List Layer
  go _       []       = []
  go zero    xs       = run xs
  go (suc k) (x ∷ xs) = x ∷ go k xs

-- A new layer above the active one, made active (L-2), on its level; inside
-- a clipping group it is clipped too (L-19). L-100: with an open group
-- active, it goes into the group, on top of its contents.
push : Kind → Bool → Stack → Stack
push k m (stack ls a n) =
  if groupAt a ls ∧ expandedAt a ls
  then stack (insertAt a (record (made n k m) { depth = suc (depthAt a ls) }) ls) a (suc n)
  else stack (insertAbove a (record (made n k m) { clipped = inGroup a ls ; depth = depthAt a ls }) ls) (suc a) (suc n)

pushMany : ℕ → Kind → Bool → Stack → Stack
pushMany zero    k m s = s
pushMany (suc c) k m s = pushMany c k m (push k m s)

------------------------------------------------------------------------
-- The rules. `step` gives the new stack and whether content outside the
-- model (pixels, masks, text, names, parameters) changed.

Outcome : Set
Outcome = Stack × Bool

-- Only the modeled stack may have changed.
same : Stack → Outcome
same s = s , false

-- Content changed iff `d`; the modeled stack is untouched.
content : Stack → Bool → Outcome
content s d = s , d

-- A rule that depends on the active layer.
onActive : Stack → (Layer → Outcome) → Outcome
onActive s f with at (active s) (layers s)
... | []    = same s
... | l ∷ _ = f l

-- The active layer replaced by f of it.
updateActive : Stack → (Layer → Layer) → Stack
updateActive (stack ls a n) f = stack (mapAt a f ls) a n

-- L-18: a change the active layer's locks refuse leaves everything as it
-- was (no step; the app says which lock).
-- L-100: a group's locks hold for everything inside it.
unlessLocked : Stack → (Layer → Bool) → (Layer → Outcome) → Outcome
unlessLocked s locked f =
  onActive s (λ l → if locked (record l { lock = orLocks (lock l) (inherited (active s) (layers s)) }) then same s else f l)

-- L-70, L-52: a pixel edit on the active layer.
editPixels : Stack → Bool → Outcome
editPixels s d = unlessLocked s pixelsLocked byKind
  where
  byKind : Layer → Outcome
  byKind l with kind l
  ... | pixels     = content s d
  ... | text       = if d then (updateActive s rasterize , true) else same s
  ... | adjustment = same s   -- refused (ours: Photoshop paints the mask)
  ... | group      = same s   -- L-100: a group has no pixels of its own

step : Stack → Event → Outcome
-- L-10, L-11: new layers go directly above the active one, active.
step s new-layer = same (push pixels false s)
-- L-11, L-100: a group is duplicated with its contents (new identities).
step (stack ls a n) duplicate =
  same (stack (take (suc a) ls ++ copy ++ drop (suc a) ls) (a + length copy) (n + length copy))
  where
  copy : List Layer
  copy = renumber n (unitOf a ls)
-- L-12: the only layer cannot be deleted; the one below becomes active,
-- or the new bottom one when the bottom layer was deleted. L-100: a group
-- goes with its contents (Delete › group and contents).
-- L-19 (owner, 2026-10-19): deleting a base releases the layers clipped to it.
-- L-18 (owner, 2026-10-24, as Adobe defines Lock all: no edits): a layer
-- under Lock all, its own or its group's, is not deleted.
step (stack ls a n) delete = unlessLocked (stack ls a n) allLocked (λ _ → same (del (start a ls)))
  where
  freed : List Layer
  freed = if clippedAt a ls then ls else releaseAbove a ls
  del : ℕ → Stack
  del b = if (b ≡ᵇ 0) ∧ (suc a ≡ᵇ length ls) then stack ls a n
          else stack (tidy (take b freed ++ drop (suc a) freed)) (b ∸ 1) n
-- L-13, L-100 (owner, 2026-10-19): moving keeps the moved layer (or group,
-- with its contents) active; it leaves its group at the group's edge,
-- enters an open group next to it and jumps over a closed one; nothing
-- happens at the edges of the stack.
step (stack ls a n) move-up = same up
  where
  b d : ℕ
  b = start a ls
  d = depthAt a ls
  u : List Layer
  u = unitOf a ls
  up : Stack
  up with at (suc a) ls
  ... | []    = stack ls a n
  ... | y ∷ _ =
    if depth y <ᵇ d
    then stack (tidy (take b ls ++ y ∷ shallower u ++ drop (suc (suc a)) ls)) (suc a) n
    else if d <ᵇ depth y
    then (if expandedAt (upTo d (suc a) ls) ls
          then stack (tidy (take b ls ++ deeper u ++ drop (suc a) ls)) a n
          else stack (tidy (take b ls ++ take (suc (upTo d (suc a) ls) ∸ suc a) (drop (suc a) ls) ++ u
                                ++ drop (suc (upTo d (suc a) ls)) ls)) (upTo d (suc a) ls) n)
    else if isGroup (kind y) ∧ expanded y
    then stack (tidy (take b ls ++ deeper u ++ drop (suc a) ls)) a n
    else stack (tidy (take b ls ++ y ∷ u ++ drop (suc (suc a)) ls)) (suc a) n
step (stack ls a n) move-down = same down
  where
  b d : ℕ
  b = start a ls
  d = depthAt a ls
  u : List Layer
  u = unitOf a ls
  dn : ℕ → Stack
  dn zero    = stack ls a n
  dn (suc c) with at c ls
  ... | []    = stack ls a n
  ... | y ∷ _ =
    if depth y <ᵇ d
    then stack (tidy (take (suc c) ls ++ shallower u ++ drop (suc a) ls)) a n
    else if isGroup (kind y) ∧ expanded y
    then stack (tidy (take c ls ++ deeper u ++ y ∷ drop (suc a) ls)) (a ∸ 1) n
    else if isGroup (kind y)
    then stack (tidy (take (start c ls) ls ++ u ++ take (suc c ∸ start c ls) (drop (start c ls) ls)
                        ++ drop (suc a) ls)) (start c ls + length u ∸ 1) n
    else stack (tidy (take c ls ++ u ++ y ∷ drop (suc a) ls)) (a ∸ 1) n
  down : Stack
  down = dn b
-- L-13 (drag), L-100: the active layer (or group, with its contents)
-- taken out and put back at position k (past the top: the top), on the
-- level of the layer then above it (inside it when that is an open
-- group, below the whole of it when a closed one); it stays active.
step (stack ls a n) (move-to k) = same (stack (tidy (take p rest ++ moveDepth d e u ++ drop p rest)) (p + length u ∸ 1) n)
  where
  b d : ℕ
  b = start a ls
  d = depthAt a ls
  u rest : List Layer
  u = unitOf a ls
  rest = take b ls ++ drop (suc a) ls
  k′ : ℕ
  k′ = k ⊓ length rest
  p e : ℕ
  p = if groupAt k′ rest ∧ not (expandedAt k′ rest) then start k′ rest else k′
  e = if inside k′ rest
      then (if groupAt k′ rest ∧ expandedAt k′ rest then suc (depthAt k′ rest) else depthAt k′ rest)
      else 0
-- L-14: merged into the layer below on its level, which keeps its identity,
-- place and level and becomes a plain pixel layer; nothing happens on the
-- bottom layer, below a group, or at a group's bottom. (ours) the merged
-- layer is shown. L-18: nothing is merged into a layer with any lock.
-- L-100: on a group, Merge group: the group and its contents become one
-- pixel layer in its place. L-18 (owner, 2026-10-24): a layer or group
-- under Lock all is not merged down either.
step (stack ls a n) merge-down = unlessLocked (stack ls a n) allLocked (λ _ →
  if groupAt a ls then same mergeGroup else same mergeLayer)
  where
  mergeGroup : Stack
  mergeGroup with at a ls
  ... | []    = stack ls a n
  ... | g ∷ _ = stack (take (start a ls) ls ++ record (made (ident g) pixels false) { clipped = clipped g ; depth = depth g ; bits = maxBits (unitOf a ls) }
                       ∷ drop (suc a) ls) (start a ls) n
  ml : ℕ → Stack
  ml zero    = stack ls a n
  ml (suc c) with at c ls
  ... | []    = stack ls a n
  ... | x ∷ _ = if anyLock x ∨ isGroup (kind x) ∨ not (depth x ≡ᵇ depthAt a ls) then stack ls a n
                else stack (tidy (mapAt c (λ l → record (made (ident l) pixels false) { clipped = clipped l ; depth = depth l ; bits = bits l ⊔ᵇ bitsAt a ls })
                                     (removeAt a ls))) c n
  mergeLayer : Stack
  mergeLayer = ml a
-- L-15: one plain pixel layer with a new identity; a single plain layer
-- is left alone (Photoshop: unavailable).
step (stack ls a n) flatten = same (flat ls)
  where
  result : Stack
  result = stack (record (made n pixels false) { bits = maxBits ls } ∷ []) zero (suc n)
  flat : List Layer → Stack
  flat []          = stack ls a n
  flat (l ∷ [])    = if plain l then stack ls a n else result
  flat (_ ∷ _ ∷ _) = result
-- L-16, L-17: positions that do not exist change nothing.
step (stack ls a n) (select k) with inside k ls
... | true  = same (stack ls k n)
... | false = same (stack ls a n)
step (stack ls a n) (toggle k) =
  same (stack (mapAt k (λ l → record l { visible = not (visible l) }) ls) a n)
-- L-20 .. L-22: attributes of the active layer, any kind.
step s (rename d)      = content s d
step s (set-opacity o) = unlessLocked s allLocked (λ _ → same (updateActive s (λ l → record l { opacity = o ⊓ 100 })))
step s (set-blend b)   = unlessLocked s allLocked (λ l →
  if isPassThrough b ∧ not (isGroup (kind l)) then same s   -- L-100: Pass Through is for groups
  else same (updateActive s (λ x → record x { blend = b })))
-- L-30: masked by the selection when there is one.
step s (add-adjustment sel) = same (push adjustment sel s)
-- L-31: only on an adjustment layer.
step s (set-adjustment d) = unlessLocked s allLocked (λ l → content s (isAdjustment (kind l) ∧ d))
-- L-32: one adjustment layer per adjustment of the look, the last active.
step s (add-look c sel) = same (pushMany c adjustment sel s)
-- L-40 .. L-43: masks, on any kind of layer.
-- L-18: the mask is frozen only by Lock all.
step s add-mask = unlessLocked s allLocked addIt
  where
  addIt : Layer → Outcome
  addIt l = if masked l then same s else same (updateActive s (λ x → record x { masked = true }))
step s delete-mask = unlessLocked s allLocked (λ _ → same (updateActive s (λ l → record l { masked = false })))
step s invert-mask = unlessLocked s allLocked (λ l → content s (masked l))
step s (refine-mask d) = unlessLocked s allLocked (λ l → content s (masked l ∧ d))
-- L-50, L-51: text layers.
step s new-text = same (push text false s)
step s (set-text d) = unlessLocked s allLocked (λ l → content s (isText (kind l) ∧ d))
-- L-60: the content (pixels, or text which stays text) and the mask move;
-- an adjustment layer has only its mask to move.
-- L-18: refused under the position lock (an image-pixels lock lets it move).
-- L-100: a group moves with its contents; it changes when anything in it
-- can move.
step s (offset m) = unlessLocked s positionLocked (λ _ → content s (m ∧ anyMovable (unitOf (active s) (layers s))))
-- L-61: scale, turn and move together (move-tool.md M-7 to M-14). The
-- identity does nothing. A pixel layer's pixels and mask change; a text
-- layer stays text under a move or a proportional scale and becomes a
-- pixel layer (L-52) under a turn or a free scale; an adjustment layer
-- has only its mask to change. L-18: refused under the position lock; the
-- image-pixels lock allows only a move. L-100: a group transforms with
-- its contents; it changes when anything in it can, and every text layer
-- in it rasterizes under a turn.
step s (transform k d) = unlessLocked s positionLocked (λ _ →
  unlessLocked s (λ l → pixelsLocked l ∧ not (isMove k)) (λ _ → transformed s))
  where
  transformed : Stack → Outcome
  transformed (stack ls a n) =
    if d ∧ anyMovable (unitOf a ls)
    then (stack (if keepsText k then ls
                 else take (start a ls) ls ++ map rasterize (unitOf a ls) ++ drop (suc a) ls) a n , true)
    else same (stack ls a n)
-- L-70, L-71: pixel edits; Match colors needs a layer below.
step s (edit-pixels d) = editPixels s d
step (stack ls zero    n) (match-below d) = same (stack ls zero n)
step (stack ls (suc a) n) (match-below d) = editPixels (stack ls (suc a) n) d
-- L-80: geometry turns every text layer into pixels when it changes
-- anything (ours: Photoshop keeps type editable).
step (stack ls a n) (geometry d) =
  if d then (stack (map rasterize ls) a n , true) else same (stack ls a n)
-- L-90 (docs/requirements/assistant.md, AS-30): a picture the assistant
-- or an agent generated becomes a pixel layer above the active one,
-- active, with a mask (from the selection; showing all without one).
step s generate = same (push pixels true s)
-- L-18: a lock of the active layer turned over. Deleting, duplicating
-- (the copy keeps the locks), reordering, renaming, hiding, flattening
-- and geometry of the whole image are not refused by any lock.
step s (lock-toggle k) = same (updateActive s (toggleLock k))
-- L-19: Create / Release clipping mask: the active layer's flag turned
-- over; the bottom layer has no base (nothing happens).
-- L-100: only onto a sibling (not out of a group).
step (stack ls a n) clip-toggle =
  if hasLower a ls then same (stack (mapAt a (λ l → record l { clipped = not (clipped l) }) ls) a n)
  else same (stack ls a n)
-- L-100 (Ctrl+G): the active layer (or group, with its contents) put in
-- a new open group, Pass Through, which takes its place and is active.
step (stack ls a n) group-layer with at a ls
... | []    = same (stack ls a n)
... | l ∷ _ = same (stack (tidy (take (start a ls) ls ++ deeper (unitOf a ls) ++ g ∷ drop (suc a) ls)) (suc a) (suc n))
  where
  g : Layer
  g = layer n true group false 100 pass-through unlocked false (depth l) true b8 0
-- L-101 (Shift+Ctrl+G; Delete › group only): the group's entry goes, its
-- contents rise a level in its place; the top of them is active.
step (stack ls a n) ungroup =
  if groupAt a ls ∧ not ((start a ls ≡ᵇ 0) ∧ (suc a ≡ᵇ length ls) ∧ (a ≡ᵇ 0))
  then same (stack (tidy (take (start a ls) ls ++ shallower (take (a ∸ start a ls) (drop (start a ls) ls)) ++ drop (suc a) ls)) (a ∸ 1) n)
  else same (stack ls a n)
-- L-102: a group shown open or closed in Layers (other layers: nothing).
step (stack ls a n) (fold k) =
  same (stack (mapAt k (λ l → if isGroup (kind l) then record l { expanded = not (expanded l) } else l) ls) a n)
-- L-114: Image › Mode: every pixel layer gets the depth; text, adjustment
-- and group layers have none of their own. No lock refuses it (it changes
-- the image, not a layer).
step (stack ls a n) (set-bits b) =
  same (stack (map (λ l → if isPixels (kind l) then record l { bits = b } else l) ls) a n)
-- L-130 .. L-135: layer styles of the active layer. Pixel, text and group
-- layers have them, adjustment layers do not; each command that cannot
-- apply (no such layer, none to change, nine already) changes nothing.
-- L-18: Lock all refuses every one of them. (ours, 2026-11-05)
step s add-style = unlessLocked s allLocked (λ l →
  if styleable (kind l) ∧ (styles l <ᵇ maxStyles)
  then same (updateActive s (λ m → record m { styles = suc (styles m) }))
  else same s)
step s (edit-style d) = unlessLocked s allLocked (λ l → content s (styleable (kind l) ∧ (0 <ᵇ styles l) ∧ d))
step s remove-style = unlessLocked s allLocked (λ l →
  if styleable (kind l) ∧ (0 <ᵇ styles l)
  then same (updateActive s (λ m → record m { styles = styles m ∸ 1 }))
  else same s)
step s clear-styles = unlessLocked s allLocked (λ l →
  if styleable (kind l) ∧ (0 <ᵇ styles l)
  then same (updateActive s (λ m → record m { styles = 0 }))
  else same s)
-- L-135: the copied layer's n styles (at most nine); a step iff their
-- number or their settings (d) differ from the layer's.
step s (paste-styles k d) = unlessLocked s allLocked (λ l →
  if styleable (kind l)
  then updateActive s (λ m → record m { styles = k ⊓ maxStyles }) , d
  else same s)

------------------------------------------------------------------------
-- Changes and history.

sameKind : Kind → Kind → Bool
sameKind pixels     pixels     = true
sameKind text       text       = true
sameKind adjustment adjustment = true
sameKind group      group      = true
sameKind _          _          = false

sameB : Bool → Bool → Bool
sameB true  true  = true
sameB false false = true
sameB _     _     = false

sameLayer : Layer → Layer → Bool
sameLocks : Locks → Locks → Bool
sameLocks x y = sameB (Locks.alpha x) (Locks.alpha y) ∧ sameB (Locks.image x) (Locks.image y) ∧
  sameB (Locks.position x) (Locks.position y) ∧ sameB (Locks.all x) (Locks.all y)

sameLayer x y =
  (ident x ≡ᵇ ident y) ∧ sameB (visible x) (visible y) ∧ sameKind (kind x) (kind y) ∧
  sameB (masked x) (masked y) ∧ (opacity x ≡ᵇ opacity y) ∧ (blendIndex (blend x) ≡ᵇ blendIndex (blend y)) ∧
  sameLocks (lock x) (lock y) ∧ sameB (clipped x) (clipped y) ∧ (depth x ≡ᵇ depth y) ∧ sameB (expanded x) (expanded y) ∧
  sameBits (bits x) (bits y) ∧ (styles x ≡ᵇ styles y)

sameLayers : List Layer → List Layer → Bool
sameLayers []       []       = true
sameLayers []       (_ ∷ _)  = false
sameLayers (_ ∷ _)  []       = false
sameLayers (x ∷ xs) (y ∷ ys) = sameLayer x y ∧ sameLayers xs ys

-- Did the event change anything? (L-3: if not, it is no history step.)
changed : Stack → Outcome → Bool
changed s (t , touched) = touched ∨ not (sameLayers (layers s) (layers t) ∧ (active s ≡ᵇ active t))

-- History steps taken by a sequence of events (L-3, L-4).
stepsTaken : Stack → List Event → ℕ
stepsTaken s []       = 0
stepsTaken s (e ∷ es) with isStep e ∧ changed s (step s e)
... | true  = suc (stepsTaken (proj₁ (step s e)) es)
... | false = stepsTaken (proj₁ (step s e)) es

replay : Stack → List Event → Stack
replay s []       = s
replay s (e ∷ es) = replay (proj₁ (step s e)) es

------------------------------------------------------------------------
-- Laws.

-- L-1: a new image has exactly one layer.
fresh-one : length (layers fresh) ≡ 1
fresh-one = refl

-- L-12: the only layer is never deleted (L-18: under Lock all nothing
-- is deleted either).
delete-keeps-only : ∀ l n → step (stack (l ∷ []) zero n) delete ≡ same (stack (l ∷ []) zero n)
delete-keeps-only l n with Locks.all (lock l)
... | true  = refl
... | false = refl

-- L-15: flattening two or more layers leaves one.
flatten-one : ∀ x y ls a n → length (layers (proj₁ (step (stack (x ∷ y ∷ ls) a n) flatten))) ≡ 1
flatten-one x y ls a n = refl

-- Both branches the same: the condition does not matter.
if-same : ∀ {A : Set} b (x : A) → (if b then x else x) ≡ x
if-same true  x = refl
if-same false x = refl

-- L-14: merging on the bottom layer changes nothing (L-18: under Lock
-- all nothing is merged either).
merge-bottom : ∀ ls n → groupAt 0 ls ≡ false → step (stack ls zero n) merge-down ≡ same (stack ls zero n)
merge-bottom []       n p = refl
merge-bottom (l ∷ ls) n p rewrite p = if-same _ _

-- L-71: Match colors on the bottom layer changes nothing.
match-bottom : ∀ ls n d → step (stack ls zero n) (match-below d) ≡ same (stack ls zero n)
match-bottom ls n d = refl

-- L-80: geometry that changes nothing changes nothing.
geometry-none : ∀ s → step s (geometry false) ≡ same s
geometry-none (stack ls a n) = refl

-- L-20: renaming never changes the modeled stack.
rename-content : ∀ s d → proj₁ (step s (rename d)) ≡ s
rename-content s d = refl

-- L-4: selecting and showing/hiding are never steps.
select-no-step : ∀ k → isStep (select k) ≡ false
select-no-step k = refl

toggle-no-step : ∀ k → isStep (toggle k) ≡ false
toggle-no-step k = refl

-- L-52: rasterizing turns text into pixels and leaves other kinds alone.
rasterize-text : ∀ n v m o b k c d e dp st → rasterize (layer n v text m o b k c d e dp st) ≡ layer n v pixels m o b k c d e dp st
rasterize-text n v m o b k c d e dp st = refl

rasterize-pixels : ∀ n v m o b k c d e dp st → rasterize (layer n v pixels m o b k c d e dp st) ≡ layer n v pixels m o b k c d e dp st
rasterize-pixels n v m o b k c d e dp st = refl

rasterize-adjustment : ∀ n v m o b k c d e dp st → rasterize (layer n v adjustment m o b k c d e dp st) ≡ layer n v adjustment m o b k c d e dp st
rasterize-adjustment n v m o b k c d e dp st = refl

-- L-2, L-50: a new text layer is text, directly above the active layer,
-- and active.
new-text-on-top : ∀ n →
  step (stack (made 0 pixels false ∷ []) zero n) new-text ≡ same (stack (made 0 pixels false ∷ made n text false ∷ []) 1 (suc n))
new-text-on-top n = refl

-- L-90: a generated picture is a masked pixel layer directly above the
-- active layer, and active.
generate-on-top : ∀ n →
  step (stack (made 0 pixels false ∷ []) zero n) generate ≡ same (stack (made 0 pixels false ∷ made n pixels true ∷ []) 1 (suc n))
generate-on-top n = refl

-- L-13 (drag): dropping the active layer where it is changes nothing.
move-to-same : ∀ n →
  step (stack (made 0 pixels false ∷ made 1 pixels false ∷ []) 1 n) (move-to 1)
    ≡ same (stack (made 0 pixels false ∷ made 1 pixels false ∷ []) 1 n)
move-to-same n = refl

-- L-13 (drag): the top layer dragged to the bottom is at the bottom, active.
move-to-bottom : ∀ n →
  step (stack (made 0 pixels false ∷ made 1 pixels false ∷ made 2 pixels false ∷ []) 2 n) (move-to 0)
    ≡ same (stack (made 2 pixels false ∷ made 0 pixels false ∷ made 1 pixels false ∷ []) 0 n)
move-to-bottom n = refl

-- L-18: a lock is no History step.
lock-no-step : ∀ k → isStep (lock-toggle k) ≡ false
lock-no-step k = refl

-- L-18: with its image pixels locked, a pixel edit changes nothing.
pixels-lock-refuses-paint : ∀ n v m o b a p n′ c d e dp st →
  step (stack (layer n v pixels m o b (locks a true p false) c d e dp st ∷ []) zero n′) (edit-pixels true)
    ≡ same (stack (layer n v pixels m o b (locks a true p false) c d e dp st ∷ []) zero n′)
pixels-lock-refuses-paint n v m o b a p n′ c d e dp st = refl

-- L-18 (owner, 2026-10-19): an image-pixels lock lets the layer move.
pixels-lock-lets-it-move : ∀ n v m o b a n′ c d e dp st →
  step (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′) (offset true)
    ≡ content (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′) true
pixels-lock-lets-it-move n v m o b a n′ c d e dp st = refl

-- L-18: with its position locked, the layer does not move.
position-lock-refuses-move : ∀ n v k m o b a p n′ c d e dp st →
  step (stack (layer n v k m o b (locks a p true false) c d e dp st ∷ []) zero n′) (offset true)
    ≡ same (stack (layer n v k m o b (locks a p true false) c d e dp st ∷ []) zero n′)
position-lock-refuses-move n v k m o b a p n′ c d e dp st = refl

-- L-61: a proportional scale keeps a text layer editable.
scale-keeps-text : ∀ n v m o b c d e dp st n′ →
  step (stack (layer n v text m o b unlocked c d e dp st ∷ []) zero n′) (transform scaled true)
    ≡ content (stack (layer n v text m o b unlocked c d e dp st ∷ []) zero n′) true
scale-keeps-text n v m o b c d e dp st n′ = refl

-- L-61, L-52: a turn makes a text layer a pixel layer.
turn-rasterizes-text : ∀ n v m o b c d e dp st n′ →
  step (stack (layer n v text m o b unlocked c d e dp st ∷ []) zero n′) (transform turned true)
    ≡ (stack (layer n v pixels m o b unlocked c d e dp st ∷ []) zero n′ , true)
turn-rasterizes-text n v m o b c d e dp st n′ = refl

-- L-61: a transform that changes nothing is no step.
transform-identity : ∀ n v k m o b c d e dp st n′ s →
  step (stack (layer n v k m o b unlocked c d e dp st ∷ []) zero n′) (transform s false)
    ≡ same (stack (layer n v k m o b unlocked c d e dp st ∷ []) zero n′)
transform-identity n v k m o b c d e dp st n′ s = refl

-- L-61: an adjustment layer without a mask has nothing to transform.
adjustment-needs-mask : ∀ n v o b c d e dp st n′ s →
  step (stack (layer n v adjustment false o b unlocked c d e dp st ∷ []) zero n′) (transform s true)
    ≡ same (stack (layer n v adjustment false o b unlocked c d e dp st ∷ []) zero n′)
adjustment-needs-mask n v o b c d e dp st n′ s = refl

-- L-61, L-18: the position lock refuses every transform.
position-lock-refuses-transform : ∀ n v k m o b a p n′ c d e dp st s →
  step (stack (layer n v k m o b (locks a p true false) c d e dp st ∷ []) zero n′) (transform s true)
    ≡ same (stack (layer n v k m o b (locks a p true false) c d e dp st ∷ []) zero n′)
position-lock-refuses-transform n v k m o b a p n′ c d e dp st s = refl

-- L-61, L-18 (M-13): the image-pixels lock allows a move alone, not a scale.
pixels-lock-lets-transform-move : ∀ n v m o b a n′ c d e dp st →
  step (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′) (transform moved true)
    ≡ content (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′) true
pixels-lock-lets-transform-move n v m o b a n′ c d e dp st = refl

pixels-lock-refuses-scale : ∀ n v m o b a n′ c d e dp st →
  step (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′) (transform scaled true)
    ≡ same (stack (layer n v pixels m o b (locks a true false false) c d e dp st ∷ []) zero n′)
pixels-lock-refuses-scale n v m o b a n′ c d e dp st = refl

-- L-18 (owner, 2026-10-19): nothing is merged into a locked layer.
merge-into-locked : ∀ n →
  step (stack (record (made 0 pixels false) { lock = locks false false false true } ∷ made 1 pixels false ∷ []) 1 n) merge-down
    ≡ same (stack (record (made 0 pixels false) { lock = locks false false false true } ∷ made 1 pixels false ∷ []) 1 n)
merge-into-locked n = refl

-- L-18 (owner, 2026-10-24): Lock all refuses deleting and merging down
-- the locked layer; grouping and clipping it stay allowed.
delete-all-locked : ∀ n →
  step (stack (made 0 pixels false ∷ record (made 1 pixels false) { lock = locks false false false true } ∷ []) 1 n) delete
    ≡ same (stack (made 0 pixels false ∷ record (made 1 pixels false) { lock = locks false false false true } ∷ []) 1 n)
delete-all-locked n = refl

merge-all-locked : ∀ n →
  step (stack (made 0 pixels false ∷ record (made 1 pixels false) { lock = locks false false false true } ∷ []) 1 n) merge-down
    ≡ same (stack (made 0 pixels false ∷ record (made 1 pixels false) { lock = locks false false false true } ∷ []) 1 n)
merge-all-locked n = refl

-- L-18: transparency and image pixels are not offered on a text layer.
text-has-no-pixel-lock : ∀ n v m o b k c d e dp st →
  toggleLock lock-pixels (layer n v text m o b k c d e dp st) ≡ layer n v text m o b k c d e dp st
text-has-no-pixel-lock n v m o b k c d e dp st = refl

-- L-19: the bottom layer cannot be clipped.
clip-bottom : ∀ ls n → step (stack ls zero n) clip-toggle ≡ same (stack ls zero n)
clip-bottom ls n = refl

-- L-19 (owner, 2026-10-19): a new layer made while a clipped layer is
-- active is clipped.
new-joins-group : ∀ n →
  clippedAt 2 (layers (proj₁ (step (stack (made 0 pixels false ∷ record (made 1 pixels false) { clipped = true } ∷ []) 1 n) new-layer))) ≡ true
new-joins-group n = refl

-- L-19 (owner, 2026-10-19): deleting a base releases the layer clipped to it.
delete-base-releases : ∀ n →
  clippedAt 1 (layers (proj₁ (step (stack (made 0 pixels false ∷ made 1 pixels false ∷ record (made 2 pixels false) { clipped = true } ∷ []) 1 n) delete))) ≡ false
delete-base-releases n = refl

-- L-100, L-101: grouping a layer and ungrouping it gives the layers back.
group-ungroup : ∀ n →
  layers (proj₁ (step (proj₁ (step (stack (made 0 pixels false ∷ []) zero n) group-layer)) ungroup))
    ≡ made 0 pixels false ∷ []
group-ungroup n = refl

-- L-100 (owner, 2026-10-19): moving up into an open group puts the layer
-- in it (at its bottom); it stays where it is in the list, a level deeper.
up-into-open : ∀ n →
  map depth (layers (proj₁ (step (stack (made 0 pixels false ∷ made 1 pixels false ∷ made 2 group false ∷ []) 1 n) move-up)))
    ≡ 0 ∷ 1 ∷ 0 ∷ []
up-into-open n = refl

-- L-100 (owner, 2026-10-19): moving up past a closed group jumps over it
-- and its contents.
up-over-closed : ∀ n →
  map ident (layers (proj₁ (step (stack (made 0 pixels false ∷ made 1 pixels false
      ∷ record (made 2 pixels false) { depth = 1 } ∷ record (made 3 group false) { expanded = false } ∷ []) 1 n) move-up)))
    ≡ 0 ∷ 2 ∷ 3 ∷ 1 ∷ []
up-over-closed n = refl

-- L-18, L-100: a group locked all refuses a pixel edit inside it.
group-lock-holds : ∀ n →
  step (stack (record (made 0 pixels false) { depth = 1 } ∷ record (made 1 group false) { lock = locks false false false true } ∷ []) 0 n) (edit-pixels true)
    ≡ same (stack (record (made 0 pixels false) { depth = 1 } ∷ record (made 1 group false) { lock = locks false false false true } ∷ []) 0 n)
group-lock-holds n = refl

-- L-19, L-100: a group's bottom layer cannot be clipped out of the group.
no-clip-out-of-group : ∀ n →
  step (stack (made 0 pixels false ∷ record (made 1 pixels false) { depth = 1 } ∷ made 2 group false ∷ []) 1 n) clip-toggle
    ≡ same (stack (made 0 pixels false ∷ record (made 1 pixels false) { depth = 1 } ∷ made 2 group false ∷ []) 1 n)
no-clip-out-of-group n = refl

-- L-114: Image › Mode gives every pixel layer the depth and leaves the other
-- kinds alone.
set-bits-pixels : ∀ n b →
  layers (proj₁ (step (stack (made 0 pixels false ∷ made 1 adjustment false ∷ made 2 text false ∷ []) 2 n) (set-bits b)))
    ≡ record (made 0 pixels false) { bits = b } ∷ made 1 adjustment false ∷ made 2 text false ∷ []
set-bits-pixels n b = refl

-- L-114: it changes nothing when every pixel layer already has the depth
-- (no step), and is a step when one does not (16 to 32 bits too, L-121).
set-bits-same : ∀ n → changed (stack (made 0 pixels false ∷ []) zero n) (step (stack (made 0 pixels false ∷ []) zero n) (set-bits b8)) ≡ false
set-bits-same n = refl

set-bits-step : ∀ n → changed (stack (made 0 pixels false ∷ []) zero n) (step (stack (made 0 pixels false ∷ []) zero n) (set-bits b16)) ≡ true
set-bits-step n = refl

set-bits-16-to-32 : ∀ n →
  changed (stack (record (made 0 pixels false) { bits = b16 } ∷ []) zero n)
          (step (stack (record (made 0 pixels false) { bits = b16 } ∷ []) zero n) (set-bits b32)) ≡ true
set-bits-16-to-32 n = refl

-- L-113: merging a 16-bit layer into an 8-bit one, or the reverse, gives a
-- 16-bit layer; two 8-bit layers an 8-bit one; L-123: light and anything
-- give light.
merge-carries-deep : ∀ n →
  layers (proj₁ (step (stack (made 0 pixels false ∷ record (made 1 pixels false) { bits = b16 } ∷ []) 1 n) merge-down))
    ≡ record (made 0 pixels false) { bits = b16 } ∷ []
merge-carries-deep n = refl

merge-carries-light : ∀ n →
  layers (proj₁ (step (stack (record (made 0 pixels false) { bits = b32 } ∷ record (made 1 pixels false) { bits = b16 } ∷ []) 1 n) merge-down))
    ≡ record (made 0 pixels false) { bits = b32 } ∷ []
merge-carries-light n = refl

merge-8-stays-8 : ∀ n →
  layers (proj₁ (step (stack (made 0 pixels false ∷ made 1 pixels false ∷ []) 1 n) merge-down))
    ≡ made 0 pixels false ∷ []
merge-8-stays-8 n = refl

-- L-113: flattening a stack with a 16-bit layer gives a 16-bit layer.
flatten-carries-deep : ∀ n →
  step (stack (made 0 pixels false ∷ record (made 1 pixels false) { bits = b16 } ∷ []) 1 n) flatten
    ≡ same (stack (record (made n pixels false) { bits = b16 } ∷ []) zero (suc n))
flatten-carries-deep n = refl

-- L-110: a new layer is 8-bit; a copy is as deep as its original.
duplicate-keeps-deep : ∀ n →
  bitsAt 1 (layers (proj₁ (step (stack (record (made 0 pixels false) { bits = b32 } ∷ []) zero n) duplicate))) ≡ b32
duplicate-keeps-deep n = refl

------------------------------------------------------------------------
-- Layer styles (L-130 .. L-136).

-- A pixel layer with k styles, and a stack of it alone.
styled : ℕ → Layer
styled k = record (made 0 pixels false) { styles = k }

lone : Layer → ℕ → Stack
lone l n = stack (l ∷ []) zero n

-- L-131: adding a style gives the layer one more, and is a step.
add-style-adds : ∀ n → layers (proj₁ (step (lone (styled 2) n) add-style)) ≡ styled 3 ∷ []
add-style-adds n = refl

add-style-step : ∀ n → changed (lone (styled 0) n) (step (lone (styled 0) n) add-style) ≡ true
add-style-step n = refl

-- L-130: an adjustment layer has no styles: adding one changes nothing.
add-style-adjustment : ∀ n →
  step (stack (made 0 pixels false ∷ made 1 adjustment false ∷ []) 1 n) add-style
    ≡ same (stack (made 0 pixels false ∷ made 1 adjustment false ∷ []) 1 n)
add-style-adjustment n = refl

-- L-131: nine styles (one of each kind) are the most.
add-style-at-nine : ∀ n → step (lone (styled 9) n) add-style ≡ same (lone (styled 9) n)
add-style-at-nine n = refl

-- L-18: Lock all refuses adding, changing, removing, clearing and pasting.
locked-all : Layer → Layer
locked-all l = record l { lock = record (lock l) { all = true } }

lock-all-refuses-styles : ∀ n k d →
  (step (lone (locked-all (styled 2)) n) add-style ≡ same (lone (locked-all (styled 2)) n)) ×
  (step (lone (locked-all (styled 2)) n) (edit-style d) ≡ same (lone (locked-all (styled 2)) n)) ×
  (step (lone (locked-all (styled 2)) n) remove-style ≡ same (lone (locked-all (styled 2)) n)) ×
  (step (lone (locked-all (styled 2)) n) clear-styles ≡ same (lone (locked-all (styled 2)) n)) ×
  (step (lone (locked-all (styled 2)) n) (paste-styles k d) ≡ same (lone (locked-all (styled 2)) n))
lock-all-refuses-styles n k d = refl , refl , refl , refl , refl

-- L-132: changing the settings of a style is a step iff they differ, and
-- needs a style.
edit-style-differs : ∀ n → changed (lone (styled 1) n) (step (lone (styled 1) n) (edit-style true)) ≡ true
edit-style-differs n = refl

edit-style-same : ∀ n → changed (lone (styled 1) n) (step (lone (styled 1) n) (edit-style false)) ≡ false
edit-style-same n = refl

edit-style-needs-one : ∀ n → changed (lone (styled 0) n) (step (lone (styled 0) n) (edit-style true)) ≡ false
edit-style-needs-one n = refl

-- L-133: removing a style leaves one fewer; with none it changes nothing.
remove-style-removes : ∀ n → layers (proj₁ (step (lone (styled 3) n) remove-style)) ≡ styled 2 ∷ []
remove-style-removes n = refl

remove-style-needs-one : ∀ n → changed (lone (styled 0) n) (step (lone (styled 0) n) remove-style) ≡ false
remove-style-needs-one n = refl

-- L-134: clearing leaves none, a step iff there were any.
clear-styles-clears : ∀ n → layers (proj₁ (step (lone (styled 5) n) clear-styles)) ≡ styled 0 ∷ []
clear-styles-clears n = refl

clear-styles-step : ∀ n → changed (lone (styled 5) n) (step (lone (styled 5) n) clear-styles) ≡ true
clear-styles-step n = refl

clear-none-no-step : ∀ n → changed (lone (styled 0) n) (step (lone (styled 0) n) clear-styles) ≡ false
clear-none-no-step n = refl

-- L-135: pasting gives the layer the copied number of styles (no more than
-- nine); a step iff the number or the settings differ.
paste-gives-the-copied : ∀ n → layers (proj₁ (step (lone (styled 1) n) (paste-styles 4 false))) ≡ styled 4 ∷ []
paste-gives-the-copied n = refl

paste-caps-at-nine : ∀ n → layers (proj₁ (step (lone (styled 1) n) (paste-styles 20 false))) ≡ styled 9 ∷ []
paste-caps-at-nine n = refl

paste-same-is-no-step : ∀ n → changed (lone (styled 2) n) (step (lone (styled 2) n) (paste-styles 2 false)) ≡ false
paste-same-is-no-step n = refl

paste-settings-are-a-step : ∀ n → changed (lone (styled 2) n) (step (lone (styled 2) n) (paste-styles 2 true)) ≡ true
paste-settings-are-a-step n = refl

paste-number-is-a-step : ∀ n → changed (lone (styled 2) n) (step (lone (styled 2) n) (paste-styles 3 false)) ≡ true
paste-number-is-a-step n = refl

-- L-130: nothing is pasted onto an adjustment layer.
paste-adjustment : ∀ n k d →
  step (stack (made 0 pixels false ∷ made 1 adjustment false ∷ []) 1 n) (paste-styles k d)
    ≡ same (stack (made 0 pixels false ∷ made 1 adjustment false ∷ []) 1 n)
paste-adjustment n k d = refl

-- L-136: merging a styled layer into the one below draws the styles into
-- the pixels: the merged layer has none; flattening likewise.
merge-draws-styles : ∀ n →
  layers (proj₁ (step (stack (made 0 pixels false ∷ styled 3 ∷ []) 1 n) merge-down)) ≡ made 0 pixels false ∷ []
merge-draws-styles n = refl

flatten-draws-styles : ∀ n →
  layers (proj₁ (step (stack (styled 2 ∷ record (made 1 pixels false) { styles = 4 } ∷ []) 1 n) flatten)) ≡ made n pixels false ∷ []
flatten-draws-styles n = refl

-- L-136: a new layer starts with no styles.
new-layer-no-styles : ∀ n → styles (made n pixels false) ≡ 0
new-layer-no-styles n = refl
