{-# OPTIONS --safe #-}
-- The docked operation panel.
--
-- Decided by the product owner (2026-10-08): docked panel; a pin
-- (a pinned tool stays open after Apply, otherwise it closes); "copy
-- Photoshop" for switching images and Esc. Photoshop's filter dialogs are
-- modal, so the closest behavior for switching images is its Properties
-- panel: it stays open and follows the active image. Esc cancels, as in a
-- Photoshop dialog. Painting with the brush ("Use for brush") is outside
-- this module.
module Panel where

open import Data.Bool.Base using (Bool; true; false; not)
open import Data.Maybe.Base using (Maybe; just; nothing)
open import Data.String.Base using (String)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

data Event : Set where
  -- Choose an operation (menu, palette, gallery): it opens in the panel.
  open-op     : String → Event
  -- Apply succeeded.
  apply       : Event
  -- Apply failed: the operation could not run on this picture. Decided
  -- by the product owner (2026-10-17): the panel stays as it is, with a
  -- visible error, so the settings can be changed and tried again.
  apply-failed : Event
  cancel      : Event
  escape      : Event
  -- Another image becomes the active one.
  switch-image : Event
  toggle-pin  : Event

record Panel : Set where
  constructor panel
  field
    -- The open operation, if any.
    current : Maybe String
    pinned  : Bool

open Panel public

step : Panel → Event → Panel
step (panel c p) (open-op o)  = panel (just o) p
-- A pinned operation stays open after Apply; an unpinned one closes.
step (panel c true)  apply    = panel c true
step (panel c false) apply    = panel nothing false
step (panel c p) apply-failed = panel c p
step (panel c p) cancel       = panel nothing p
step (panel c p) escape       = panel nothing p
-- The panel follows the active image (Photoshop's Properties panel).
step (panel c p) switch-image = panel c p
step (panel c p) toggle-pin   = panel c (not p)

------------------------------------------------------------------------
-- Laws.

switching-keeps-operation : ∀ c p → current (step (panel c p) switch-image) ≡ c
switching-keeps-operation c p = refl

escape-closes : ∀ c p → current (step (panel c p) escape) ≡ nothing
escape-closes c p = refl

pinned-apply-keeps : ∀ c → step (panel c true) apply ≡ panel c true
pinned-apply-keeps c = refl

-- A failed Apply closes nothing, pinned or not.
failed-apply-keeps : ∀ c p → step (panel c p) apply-failed ≡ panel c p
failed-apply-keeps c p = refl
