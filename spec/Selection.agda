{-# OPTIONS --safe #-}
-- What the selection becomes after each selection command.
--
-- Decided by the product owner (2026-10-08): "copy Photoshop". Pixels are
-- modeled as a row of booleans (selected or not); soft edges (feathering)
-- are outside this module. The implementation's masks hold 0..255, and a
-- hard mask (0 or 255 only) must behave exactly as stated here.
module Selection where

open import Data.Bool.Base using (Bool; true; false; _∧_; _∨_; not)
open import Data.List.Base using (List; []; _∷_; map; zipWith)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

-- The selection of an image. `whole` is "nothing selected": in Photoshop,
-- as here, every command then applies to the whole image.
data Sel : Set where
  whole : Sel
  area  : List Bool → Sel

-- How a newly drawn shape combines with the current selection
-- (Photoshop: new, add to, subtract from, intersect with selection).
data Mode : Set where
  replace   : Mode
  add       : Mode
  subtract  : Mode
  intersect : Mode

anySelected : List Bool → Bool
anySelected []          = false
anySelected (true ∷ _)  = true
anySelected (false ∷ m) = anySelected m

-- A result with no selected pixel deselects (Photoshop: "No pixels are
-- selected" and the selection is dropped), so later commands apply to the
-- whole image.
selected : List Bool → Sel
selected m with anySelected m
... | true  = area m
... | false = whole

andNot : Bool → Bool → Bool
andNot a b = a ∧ not b

combine : Sel → Mode → List Bool → Sel
-- A new selection replaces whatever was there.
combine whole    replace   m = selected m
combine (area _) replace   m = selected m
-- Adding with nothing selected starts a new selection.
combine whole    add       m = selected m
combine (area c) add       m = selected (zipWith _∨_ c m)
-- Subtracting from, or intersecting with, no selection does nothing
-- (Photoshop). Product owner, 2026-10-08: "copy Photoshop"; the intersect
-- row is our understanding of Photoshop, not verified against it.
combine whole    subtract  m = whole
combine (area c) subtract  m = selected (zipWith andNot c m)
combine whole    intersect m = whole
combine (area c) intersect m = selected (zipWith _∧_ c m)

-- Select ▸ Inverse is unavailable with no selection (Photoshop), so it
-- changes nothing; otherwise it selects exactly the unselected pixels.
invert : Sel → Sel
invert whole    = whole
invert (area c) = selected (map not c)

------------------------------------------------------------------------
-- Laws the rules above must keep (checked by Agda, not by tests).

subtract-from-whole : ∀ m → combine whole subtract m ≡ whole
subtract-from-whole m = refl

intersect-with-whole : ∀ m → combine whole intersect m ≡ whole
intersect-with-whole m = refl

invert-whole : invert whole ≡ whole
invert-whole = refl

-- Replacing ignores the old selection entirely.
replace-forgets : ∀ s t m → combine s replace m ≡ combine t replace m
replace-forgets whole    whole    m = refl
replace-forgets whole    (area _) m = refl
replace-forgets (area _) whole    m = refl
replace-forgets (area _) (area _) m = refl
