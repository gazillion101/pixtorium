{-# OPTIONS --safe #-}
-- The undo history of one image.
--
-- Decided by the product owner (2026-10-08): "copy Photoshop". Photoshop
-- keeps 50 history states by default; selection changes are history
-- states like any edit; a command that fails leaves no state behind.
-- Image contents are abstracted away: a step is known by its label.
module History where

open import Data.List.Base using (List; []; _∷_; take; reverse; foldl)
open import Data.Nat.Base using (ℕ)
open import Data.String.Base using (String)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

-- Things that happen to an image.
data Event : Set where
  -- A command that changed the image or its selection, by label.
  edit : String → Event
  -- A command that failed, or one that changed nothing (e.g. subtracting
  -- from no selection: "nothing happens" in Photoshop). Our reading of
  -- the product owner's "copy Photoshop" (2026-10-08): no step either way.
  fail : Event
  undo : Event
  redo : Event

-- Photoshop's default number of history states.
limit : ℕ
limit = 50

-- `done`: steps that can be undone, most recent first.
-- `undone`: steps that can be redone, next first.
record History : Set where
  constructor history
  field
    done   : List String
    undone : List String

open History public

empty : History
empty = history [] []

step : History → Event → History
-- A new step forgets what was undone (it can no longer be redone) and
-- drops the oldest step beyond the limit.
step (history d u) (edit l) = history (take limit (l ∷ d)) []
step h             fail     = h
step (history []      u) undo = history [] u
step (history (l ∷ d) u) undo = history d (l ∷ u)
step (history d []      ) redo = history d []
step (history d (l ∷ u)) redo = history (l ∷ d) u

replay : List Event → History
replay = foldl step empty

-- Oldest first, as a History panel lists them.
doneOldestFirst : History → List String
doneOldestFirst h = reverse (done h)

------------------------------------------------------------------------
-- Laws.

-- Undo then redo returns to the same history.
undo-redo : ∀ l d u → step (step (history (l ∷ d) u) undo) redo ≡ history (l ∷ d) u
undo-redo l d u = refl

-- Redo then undo returns to the same history.
redo-undo : ∀ l d u → step (step (history d (l ∷ u)) redo) undo ≡ history d (l ∷ u)
redo-undo l d u = refl

-- A failed command changes nothing.
fail-inert : ∀ h → step h fail ≡ h
fail-inert h = refl

-- Any new step empties the redo list.
edit-clears-redo : ∀ h l → undone (step h (edit l)) ≡ []
edit-clears-redo (history d u) l = refl
