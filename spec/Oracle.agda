{-# OPTIONS --safe #-}
-- Wire adapter only: the rules are in Selection, History and Panel.
-- One line in, one line out (spec-oracle skill, agda-guardrails):
--
--   vocab                          → {"modes":[..],"history_events":[..],"panel_events":[..]}
--   combine <sel> <mode> <bits>    → {"sel":"whole"} or {"sel":"0110"}
--   invert <sel>                   → the same
--   history <event> ...            → {"done":[oldest..],"undone":[next..]}
--   panel <0|1> <event> ...        → {"open":"name" or null,"pinned":true|false}
--   layers <event> ...             → {"ids":[..],"visible":[..],"kinds":[..],"masked":[..],
--                                     "opacity":[..],"blend":[..],"locks":["apmA"..],"clipped":[..],"depth":[..],"expanded":[..],"bits":[..],"styles":[..],"active":k,"steps":s}
--                                     (a lock's letter where it is on, "-" where off)
--
-- <sel> is "whole" or a row of 0/1 pixels; history events are edit:<label>,
-- fail, undo, redo; panel events are open:<name>, apply, cancel, escape,
-- switch, pin, apply-failed; layer events are new, dup, delete, up, down, merge, flatten,
-- select:<k>, toggle:<k> (k a position from the bottom), rename:<b>,
-- opacity:<n>, blend:<i> (0..17, Layers.blendIndex), adj:<s>, setadj:<b>,
-- look:<n>:<s>, mask, delmask, invmask, refine:<b>, text, settext:<b>,
-- offset:<b>, transform:moved|scaled|turned:<b>, paint:<b>, match:<b>,
-- geometry:<b>, generate, lock:alpha|pixels|position|all, clip, group,
-- ungroup, fold:<k>, style, editstyle:<b>, rmstyle, clearstyles,
-- paste:<n>:<b> (n styles copied; L-130 to L-135), bits:<0|1|2> (8, 16 or 32 bits; b: 1 when the content differs afterwards, s: 1 with a
-- selection; Layers.agda's Event).
--
--   assistant <event> ...          → {"record":[..],"pending":b,"answered":b}
--
-- assistant events are edit:<label>, adjust:<label>, fail, check, answer
-- (Assistant.agda). Labels and names contain no spaces or quotes. JSON is
-- built by concatenation on purpose (skill: a JSON library is more code
-- than trust).
module Oracle where

open import Data.Bool.Base using (Bool; true; false)
open import Data.Char.Base using (Char)
open import Data.List.Base using (List; []; _∷_; map; foldr)
open import Data.List.Membership.Propositional using (_∈_)
open import Data.List.Relation.Unary.Any using (here; there)
open import Data.Maybe.Base using (Maybe; just; nothing)
open import Data.String.Base using (String; _++_; intersperse; toList; fromList)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

open import Selection
import History as H
import Panel as P
import Layers as L
import Assistant as A
open import Data.Nat.Base using (ℕ; zero; suc; _*_; _+_)
open import Data.Nat.Show using (show)

------------------------------------------------------------------------
-- Vocabulary, with completeness and round-trip proofs (skill rule 5).

modeP : String → Maybe Mode
modeP "replace"   = just replace
modeP "add"       = just add
modeP "subtract"  = just subtract
modeP "intersect" = just intersect
modeP _           = nothing

modeText : Mode → String
modeText replace   = "replace"
modeText add       = "add"
modeText subtract  = "subtract"
modeText intersect = "intersect"

allModes : List Mode
allModes = replace ∷ add ∷ subtract ∷ intersect ∷ []

allModes-complete : ∀ m → m ∈ allModes
allModes-complete replace   = here refl
allModes-complete add       = there (here refl)
allModes-complete subtract  = there (there (here refl))
allModes-complete intersect = there (there (there (here refl)))

modeP-modeText : ∀ m → modeP (modeText m) ≡ just m
modeP-modeText replace   = refl
modeP-modeText add       = refl
modeP-modeText subtract  = refl
modeP-modeText intersect = refl

-- Event kinds, without their payloads: the wire tags.
data HTag : Set where
  h-edit h-fail h-undo h-redo : HTag

hTagText : HTag → String
hTagText h-edit = "edit:"
hTagText h-fail = "fail"
hTagText h-undo = "undo"
hTagText h-redo = "redo"

allHTags : List HTag
allHTags = h-edit ∷ h-fail ∷ h-undo ∷ h-redo ∷ []

allHTags-complete : ∀ t → t ∈ allHTags
allHTags-complete h-edit = here refl
allHTags-complete h-fail = there (here refl)
allHTags-complete h-undo = there (there (here refl))
allHTags-complete h-redo = there (there (there (here refl)))

-- Every history event has a tag (adding an Event constructor fails here).
hTagOf : H.Event → HTag
hTagOf (H.edit _) = h-edit
hTagOf H.fail     = h-fail
hTagOf H.undo     = h-undo
hTagOf H.redo     = h-redo

data PTag : Set where
  p-open p-apply p-cancel p-escape p-switch p-pin p-failed : PTag

pTagText : PTag → String
pTagText p-open   = "open:"
pTagText p-apply  = "apply"
pTagText p-cancel = "cancel"
pTagText p-escape = "escape"
pTagText p-switch = "switch"
pTagText p-pin    = "pin"
pTagText p-failed = "apply-failed"

allPTags : List PTag
allPTags = p-open ∷ p-apply ∷ p-cancel ∷ p-escape ∷ p-switch ∷ p-pin ∷ p-failed ∷ []

allPTags-complete : ∀ t → t ∈ allPTags
allPTags-complete p-open   = here refl
allPTags-complete p-apply  = there (here refl)
allPTags-complete p-cancel = there (there (here refl))
allPTags-complete p-escape = there (there (there (here refl)))
allPTags-complete p-switch = there (there (there (there (here refl))))
allPTags-complete p-pin    = there (there (there (there (there (here refl)))))
allPTags-complete p-failed = there (there (there (there (there (there (here refl))))))

pTagOf : P.Event → PTag
pTagOf (P.open-op _)  = p-open
pTagOf P.apply        = p-apply
pTagOf P.cancel       = p-cancel
pTagOf P.escape       = p-escape
pTagOf P.switch-image = p-switch
pTagOf P.toggle-pin   = p-pin
pTagOf P.apply-failed = p-failed

data LTag : Set where
  l-new l-dup l-delete l-up l-down l-merge l-flatten l-select l-toggle : LTag
  l-rename l-opacity l-blend l-adj l-setadj l-look l-mask l-delmask : LTag
  l-invmask l-refine l-text l-settext l-offset l-paint l-match l-geometry : LTag
  l-generate l-moveto l-lock l-clip l-group l-ungroup l-fold l-transform l-bits : LTag
  l-style l-editstyle l-rmstyle l-clearstyles l-paste : LTag

lTagText : LTag → String
lTagText l-new      = "new"
lTagText l-dup      = "dup"
lTagText l-delete   = "delete"
lTagText l-up       = "up"
lTagText l-down     = "down"
lTagText l-merge    = "merge"
lTagText l-flatten  = "flatten"
lTagText l-select   = "select:"
lTagText l-toggle   = "toggle:"
lTagText l-rename   = "rename:"
lTagText l-opacity  = "opacity:"
lTagText l-blend    = "blend:"
lTagText l-adj      = "adj:"
lTagText l-setadj   = "setadj:"
lTagText l-look     = "look:"
lTagText l-mask     = "mask"
lTagText l-delmask  = "delmask"
lTagText l-invmask  = "invmask"
lTagText l-refine   = "refine:"
lTagText l-text     = "text"
lTagText l-settext  = "settext:"
lTagText l-offset   = "offset:"
lTagText l-paint    = "paint:"
lTagText l-match    = "match:"
lTagText l-geometry = "geometry:"
lTagText l-generate = "generate"
lTagText l-moveto   = "move:"
lTagText l-lock     = "lock:"
lTagText l-clip     = "clip"
lTagText l-group    = "group"
lTagText l-ungroup  = "ungroup"
lTagText l-fold     = "fold:"
lTagText l-transform = "transform:"
lTagText l-bits      = "bits:"
lTagText l-style     = "style"
lTagText l-editstyle = "editstyle:"
lTagText l-rmstyle   = "rmstyle"
lTagText l-clearstyles = "clearstyles"
lTagText l-paste     = "paste:"

allLTags : List LTag
allLTags = l-new ∷ l-dup ∷ l-delete ∷ l-up ∷ l-down ∷ l-merge ∷ l-flatten ∷ l-select ∷ l-toggle ∷
  l-rename ∷ l-opacity ∷ l-blend ∷ l-adj ∷ l-setadj ∷ l-look ∷ l-mask ∷ l-delmask ∷
  l-invmask ∷ l-refine ∷ l-text ∷ l-settext ∷ l-offset ∷ l-paint ∷ l-match ∷ l-geometry ∷
  l-generate ∷ l-moveto ∷ l-lock ∷ l-clip ∷ l-group ∷ l-ungroup ∷ l-fold ∷ l-transform ∷ l-bits ∷
  l-style ∷ l-editstyle ∷ l-rmstyle ∷ l-clearstyles ∷ l-paste ∷ []

-- `there` n times, then `here`.
private
  t : ∀ {x : LTag} {xs} → x ∈ xs → ∀ {y} → x ∈ (y ∷ xs)
  t p = there p

allLTags-complete : ∀ x → x ∈ allLTags
allLTags-complete l-new      = here refl
allLTags-complete l-dup      = t (here refl)
allLTags-complete l-delete   = t (t (here refl))
allLTags-complete l-up       = t (t (t (here refl)))
allLTags-complete l-down     = t (t (t (t (here refl))))
allLTags-complete l-merge    = t (t (t (t (t (here refl)))))
allLTags-complete l-flatten  = t (t (t (t (t (t (here refl))))))
allLTags-complete l-select   = t (t (t (t (t (t (t (here refl)))))))
allLTags-complete l-toggle   = t (t (t (t (t (t (t (t (here refl))))))))
allLTags-complete l-rename   = t (t (t (t (t (t (t (t (t (here refl)))))))))
allLTags-complete l-opacity  = t (t (t (t (t (t (t (t (t (t (here refl))))))))))
allLTags-complete l-blend    = t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))
allLTags-complete l-adj      = t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))
allLTags-complete l-setadj   = t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))
allLTags-complete l-look     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))
allLTags-complete l-mask     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))
allLTags-complete l-delmask  = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))
allLTags-complete l-invmask  = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))
allLTags-complete l-refine   = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))
allLTags-complete l-text     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))
allLTags-complete l-settext  = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))
allLTags-complete l-offset   = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))
allLTags-complete l-paint    = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))
allLTags-complete l-match    = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))
allLTags-complete l-geometry = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))
allLTags-complete l-generate = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))
allLTags-complete l-moveto   = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))
allLTags-complete l-lock     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))
allLTags-complete l-clip     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))
allLTags-complete l-group    = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))))
allLTags-complete l-ungroup  = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))))
allLTags-complete l-fold     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))))))
allLTags-complete l-transform = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))))))
allLTags-complete l-bits      = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))))))))
allLTags-complete l-style       = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))))))))
allLTags-complete l-editstyle   = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))))))))))
allLTags-complete l-rmstyle     = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))))))))))
allLTags-complete l-clearstyles = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl)))))))))))))))))))))))))))))))))))))
allLTags-complete l-paste       = t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (t (here refl))))))))))))))))))))))))))))))))))))))

-- Every layer event has a tag (adding an Event constructor fails here).
lTagOf : L.Event → LTag
lTagOf L.new-layer          = l-new
lTagOf L.duplicate          = l-dup
lTagOf L.delete             = l-delete
lTagOf L.move-up            = l-up
lTagOf L.move-down          = l-down
lTagOf L.merge-down         = l-merge
lTagOf L.flatten            = l-flatten
lTagOf (L.select _)         = l-select
lTagOf (L.toggle _)         = l-toggle
lTagOf (L.rename _)         = l-rename
lTagOf (L.set-opacity _)    = l-opacity
lTagOf (L.set-blend _)      = l-blend
lTagOf (L.add-adjustment _) = l-adj
lTagOf (L.set-adjustment _) = l-setadj
lTagOf (L.add-look _ _)     = l-look
lTagOf L.add-mask           = l-mask
lTagOf L.delete-mask        = l-delmask
lTagOf L.invert-mask        = l-invmask
lTagOf (L.refine-mask _)    = l-refine
lTagOf L.new-text           = l-text
lTagOf (L.set-text _)       = l-settext
lTagOf (L.offset _)         = l-offset
lTagOf (L.edit-pixels _)    = l-paint
lTagOf (L.match-below _)    = l-match
lTagOf (L.geometry _)       = l-geometry
lTagOf L.generate           = l-generate
lTagOf (L.move-to _)        = l-moveto
lTagOf (L.lock-toggle _)    = l-lock
lTagOf L.clip-toggle        = l-clip
lTagOf L.group-layer        = l-group
lTagOf L.ungroup            = l-ungroup
lTagOf (L.fold _)           = l-fold
lTagOf (L.transform _ _)    = l-transform
lTagOf (L.set-bits _)       = l-bits
lTagOf L.add-style          = l-style
lTagOf (L.edit-style _)     = l-editstyle
lTagOf L.remove-style       = l-rmstyle
lTagOf L.clear-styles       = l-clearstyles
lTagOf (L.paste-styles _ _) = l-paste

-- Blend modes by index, with completeness and round trip.
blendP : ℕ → Maybe L.Blend
blendP 0  = just L.normal
blendP 1  = just L.darken
blendP 2  = just L.multiply
blendP 3  = just L.color-burn
blendP 4  = just L.lighten
blendP 5  = just L.screen
blendP 6  = just L.color-dodge
blendP 7  = just L.add
blendP 8  = just L.overlay
blendP 9  = just L.soft-light
blendP 10 = just L.hard-light
blendP 11 = just L.difference
blendP 12 = just L.exclusion
blendP 13 = just L.subtract
blendP 14 = just L.hue
blendP 15 = just L.saturation
blendP 16 = just L.color
blendP 17 = just L.luminosity
blendP 18 = just L.pass-through
blendP _  = nothing

blendP-index : ∀ b → blendP (L.blendIndex b) ≡ just b
blendP-index L.normal      = refl
blendP-index L.darken      = refl
blendP-index L.multiply    = refl
blendP-index L.color-burn  = refl
blendP-index L.lighten     = refl
blendP-index L.screen      = refl
blendP-index L.color-dodge = refl
blendP-index L.add         = refl
blendP-index L.overlay     = refl
blendP-index L.soft-light  = refl
blendP-index L.hard-light  = refl
blendP-index L.difference  = refl
blendP-index L.exclusion   = refl
blendP-index L.subtract    = refl
blendP-index L.hue         = refl
blendP-index L.saturation  = refl
blendP-index L.color       = refl
blendP-index L.luminosity  = refl
blendP-index L.pass-through = refl

------------------------------------------------------------------------
-- Parsing.

-- Splits on single spaces (the harness never sends two in a row).
words : List Char → List (List Char)
words cs = go cs []
  where
  go : List Char → List Char → List (List Char)
  go []         []  = []
  go []         acc = foldr _∷_ [] acc ∷ []
  go (' ' ∷ cs) acc = acc ∷ go cs []
  go (c ∷ cs)   acc = go cs (snocChar acc c)
    where
    snocChar : List Char → Char → List Char
    snocChar []       x = x ∷ []
    snocChar (y ∷ ys) x = y ∷ snocChar ys x

bitsP : List Char → Maybe (List Bool)
bitsP []         = just []
bitsP ('0' ∷ cs) with bitsP cs
... | just bs = just (false ∷ bs)
... | nothing = nothing
bitsP ('1' ∷ cs) with bitsP cs
... | just bs = just (true ∷ bs)
... | nothing = nothing
bitsP (_ ∷ _)    = nothing

selP : List Char → Maybe Sel
selP ('w' ∷ 'h' ∷ 'o' ∷ 'l' ∷ 'e' ∷ []) = just whole
selP cs with bitsP cs
... | just bs = just (area bs)
... | nothing = nothing

hEventP : List Char → Maybe H.Event
hEventP ('e' ∷ 'd' ∷ 'i' ∷ 't' ∷ ':' ∷ l) = just (H.edit (fromList l))
hEventP ('f' ∷ 'a' ∷ 'i' ∷ 'l' ∷ [])      = just H.fail
hEventP ('u' ∷ 'n' ∷ 'd' ∷ 'o' ∷ [])      = just H.undo
hEventP ('r' ∷ 'e' ∷ 'd' ∷ 'o' ∷ [])      = just H.redo
hEventP _                                  = nothing

pEventP : List Char → Maybe P.Event
pEventP ('o' ∷ 'p' ∷ 'e' ∷ 'n' ∷ ':' ∷ o)            = just (P.open-op (fromList o))
pEventP ('a' ∷ 'p' ∷ 'p' ∷ 'l' ∷ 'y' ∷ [])          = just P.apply
pEventP ('a' ∷ 'p' ∷ 'p' ∷ 'l' ∷ 'y' ∷ '-' ∷ 'f' ∷ 'a' ∷ 'i' ∷ 'l' ∷ 'e' ∷ 'd' ∷ []) = just P.apply-failed
pEventP ('c' ∷ 'a' ∷ 'n' ∷ 'c' ∷ 'e' ∷ 'l' ∷ [])    = just P.cancel
pEventP ('e' ∷ 's' ∷ 'c' ∷ 'a' ∷ 'p' ∷ 'e' ∷ [])    = just P.escape
pEventP ('s' ∷ 'w' ∷ 'i' ∷ 't' ∷ 'c' ∷ 'h' ∷ [])    = just P.switch-image
pEventP ('p' ∷ 'i' ∷ 'n' ∷ [])                       = just P.toggle-pin
pEventP _                                            = nothing

digit : Char → Maybe ℕ
digit '0' = just 0
digit '1' = just 1
digit '2' = just 2
digit '3' = just 3
digit '4' = just 4
digit '5' = just 5
digit '6' = just 6
digit '7' = just 7
digit '8' = just 8
digit '9' = just 9
digit _   = nothing

natP : List Char → Maybe ℕ
natP []       = nothing
natP (c ∷ cs) = go cs (digit c)
  where
  go : List Char → Maybe ℕ → Maybe ℕ
  go _        nothing  = nothing
  go []       (just n) = just n
  go (d ∷ ds) (just n) with digit d
  ... | just k  = go ds (just (n * 10 + k))
  ... | nothing = nothing

bitP : List Char → Maybe Bool
bitP ('0' ∷ []) = just false
bitP ('1' ∷ []) = just true
bitP _          = nothing

-- `look:<n>:<s>`: the count, then the selection bit.
twoP : (ℕ → Bool → L.Event) → List Char → Maybe L.Event
twoP f cs = go cs []
  where
  go : List Char → List Char → Maybe L.Event
  go []         _   = nothing
  go (':' ∷ b)  acc with natP (rev acc) | bitP b
    where
    rev : List Char → List Char
    rev = foldr (λ c r → snoc r c) []
      where
      snoc : List Char → Char → List Char
      snoc []       x = x ∷ []
      snoc (y ∷ ys) x = y ∷ snoc ys x
  ... | just n | just s = just (f n s)
  ... | _      | _      = nothing
  go (c ∷ cs)   acc = go cs (c ∷ acc)

lookP : List Char → Maybe L.Event
lookP = twoP L.add-look

withBit : (Bool → L.Event) → List Char → Maybe L.Event
withBit f b with bitP b
... | just x  = just (f x)
... | nothing = nothing

-- 0, 1, 2: 8, 16, 32 bits.
withBits : (L.Bits → L.Event) → List Char → Maybe L.Event
withBits f ('0' ∷ []) = just (f L.b8)
withBits f ('1' ∷ []) = just (f L.b16)
withBits f ('2' ∷ []) = just (f L.b32)
withBits f _          = nothing

bitsNum : L.Bits → ℕ
bitsNum L.b8  = 0
bitsNum L.b16 = 1
bitsNum L.b32 = 2

withNat : (ℕ → L.Event) → List Char → Maybe L.Event
withNat f k with natP k
... | just n  = just (f n)
... | nothing = nothing

withBlend : List Char → Maybe L.Event
withBlend k with natP k
... | nothing = nothing
... | just n with blendP n
...   | just b  = just (L.set-blend b)
...   | nothing = nothing

lEventP : List Char → Maybe L.Event
lEventP ('n' ∷ 'e' ∷ 'w' ∷ [])                                 = just L.new-layer
lEventP ('d' ∷ 'u' ∷ 'p' ∷ [])                                 = just L.duplicate
lEventP ('d' ∷ 'e' ∷ 'l' ∷ 'e' ∷ 't' ∷ 'e' ∷ [])               = just L.delete
lEventP ('u' ∷ 'p' ∷ [])                                       = just L.move-up
lEventP ('d' ∷ 'o' ∷ 'w' ∷ 'n' ∷ [])                           = just L.move-down
lEventP ('m' ∷ 'o' ∷ 'v' ∷ 'e' ∷ ':' ∷ k)                     = withNat L.move-to k
lEventP ('m' ∷ 'e' ∷ 'r' ∷ 'g' ∷ 'e' ∷ [])                     = just L.merge-down
lEventP ('f' ∷ 'l' ∷ 'a' ∷ 't' ∷ 't' ∷ 'e' ∷ 'n' ∷ [])         = just L.flatten
lEventP ('s' ∷ 'e' ∷ 'l' ∷ 'e' ∷ 'c' ∷ 't' ∷ ':' ∷ k)         = withNat L.select k
lEventP ('t' ∷ 'o' ∷ 'g' ∷ 'g' ∷ 'l' ∷ 'e' ∷ ':' ∷ k)         = withNat L.toggle k
lEventP ('r' ∷ 'e' ∷ 'n' ∷ 'a' ∷ 'm' ∷ 'e' ∷ ':' ∷ b)         = withBit L.rename b
lEventP ('o' ∷ 'p' ∷ 'a' ∷ 'c' ∷ 'i' ∷ 't' ∷ 'y' ∷ ':' ∷ k)   = withNat L.set-opacity k
lEventP ('b' ∷ 'l' ∷ 'e' ∷ 'n' ∷ 'd' ∷ ':' ∷ k)               = withBlend k
lEventP ('a' ∷ 'd' ∷ 'j' ∷ ':' ∷ b)                           = withBit L.add-adjustment b
lEventP ('s' ∷ 'e' ∷ 't' ∷ 'a' ∷ 'd' ∷ 'j' ∷ ':' ∷ b)         = withBit L.set-adjustment b
lEventP ('l' ∷ 'o' ∷ 'o' ∷ 'k' ∷ ':' ∷ r)                     = lookP r
lEventP ('m' ∷ 'a' ∷ 's' ∷ 'k' ∷ [])                           = just L.add-mask
lEventP ('d' ∷ 'e' ∷ 'l' ∷ 'm' ∷ 'a' ∷ 's' ∷ 'k' ∷ [])         = just L.delete-mask
lEventP ('i' ∷ 'n' ∷ 'v' ∷ 'm' ∷ 'a' ∷ 's' ∷ 'k' ∷ [])         = just L.invert-mask
lEventP ('r' ∷ 'e' ∷ 'f' ∷ 'i' ∷ 'n' ∷ 'e' ∷ ':' ∷ b)         = withBit L.refine-mask b
lEventP ('l' ∷ 'o' ∷ 'c' ∷ 'k' ∷ ':' ∷ 'a' ∷ 'l' ∷ 'p' ∷ 'h' ∷ 'a' ∷ [])               = just (L.lock-toggle L.lock-alpha)
lEventP ('l' ∷ 'o' ∷ 'c' ∷ 'k' ∷ ':' ∷ 'p' ∷ 'i' ∷ 'x' ∷ 'e' ∷ 'l' ∷ 's' ∷ [])         = just (L.lock-toggle L.lock-pixels)
lEventP ('l' ∷ 'o' ∷ 'c' ∷ 'k' ∷ ':' ∷ 'p' ∷ 'o' ∷ 's' ∷ 'i' ∷ 't' ∷ 'i' ∷ 'o' ∷ 'n' ∷ []) = just (L.lock-toggle L.lock-position)
lEventP ('l' ∷ 'o' ∷ 'c' ∷ 'k' ∷ ':' ∷ 'a' ∷ 'l' ∷ 'l' ∷ [])                         = just (L.lock-toggle L.lock-all)
lEventP ('c' ∷ 'l' ∷ 'i' ∷ 'p' ∷ [])                           = just L.clip-toggle
lEventP ('g' ∷ 'r' ∷ 'o' ∷ 'u' ∷ 'p' ∷ [])                     = just L.group-layer
lEventP ('u' ∷ 'n' ∷ 'g' ∷ 'r' ∷ 'o' ∷ 'u' ∷ 'p' ∷ [])         = just L.ungroup
lEventP ('f' ∷ 'o' ∷ 'l' ∷ 'd' ∷ ':' ∷ k)                     = withNat L.fold k
lEventP ('b' ∷ 'i' ∷ 't' ∷ 's' ∷ ':' ∷ b)                     = withBits L.set-bits b
lEventP ('s' ∷ 't' ∷ 'y' ∷ 'l' ∷ 'e' ∷ [])                     = just L.add-style
lEventP ('e' ∷ 'd' ∷ 'i' ∷ 't' ∷ 's' ∷ 't' ∷ 'y' ∷ 'l' ∷ 'e' ∷ ':' ∷ b) = withBit L.edit-style b
lEventP ('r' ∷ 'm' ∷ 's' ∷ 't' ∷ 'y' ∷ 'l' ∷ 'e' ∷ [])         = just L.remove-style
lEventP ('c' ∷ 'l' ∷ 'e' ∷ 'a' ∷ 'r' ∷ 's' ∷ 't' ∷ 'y' ∷ 'l' ∷ 'e' ∷ 's' ∷ []) = just L.clear-styles
lEventP ('p' ∷ 'a' ∷ 's' ∷ 't' ∷ 'e' ∷ ':' ∷ r)                = twoP L.paste-styles r
lEventP ('t' ∷ 'e' ∷ 'x' ∷ 't' ∷ [])                           = just L.new-text
lEventP ('s' ∷ 'e' ∷ 't' ∷ 't' ∷ 'e' ∷ 'x' ∷ 't' ∷ ':' ∷ b)   = withBit L.set-text b
lEventP ('o' ∷ 'f' ∷ 'f' ∷ 's' ∷ 'e' ∷ 't' ∷ ':' ∷ b)         = withBit L.offset b
lEventP ('p' ∷ 'a' ∷ 'i' ∷ 'n' ∷ 't' ∷ ':' ∷ b)               = withBit L.edit-pixels b
lEventP ('t' ∷ 'r' ∷ 'a' ∷ 'n' ∷ 's' ∷ 'f' ∷ 'o' ∷ 'r' ∷ 'm' ∷ ':' ∷ 'm' ∷ 'o' ∷ 'v' ∷ 'e' ∷ 'd' ∷ ':' ∷ b)  = withBit (L.transform L.moved) b
lEventP ('t' ∷ 'r' ∷ 'a' ∷ 'n' ∷ 's' ∷ 'f' ∷ 'o' ∷ 'r' ∷ 'm' ∷ ':' ∷ 's' ∷ 'c' ∷ 'a' ∷ 'l' ∷ 'e' ∷ 'd' ∷ ':' ∷ b) = withBit (L.transform L.scaled) b
lEventP ('t' ∷ 'r' ∷ 'a' ∷ 'n' ∷ 's' ∷ 'f' ∷ 'o' ∷ 'r' ∷ 'm' ∷ ':' ∷ 't' ∷ 'u' ∷ 'r' ∷ 'n' ∷ 'e' ∷ 'd' ∷ ':' ∷ b) = withBit (L.transform L.turned) b
lEventP ('m' ∷ 'a' ∷ 't' ∷ 'c' ∷ 'h' ∷ ':' ∷ b)               = withBit L.match-below b
lEventP ('g' ∷ 'e' ∷ 'o' ∷ 'm' ∷ 'e' ∷ 't' ∷ 'r' ∷ 'y' ∷ ':' ∷ b) = withBit L.geometry b
lEventP ('g' ∷ 'e' ∷ 'n' ∷ 'e' ∷ 'r' ∷ 'a' ∷ 't' ∷ 'e' ∷ [])      = just L.generate
lEventP _ = nothing

-- Assistant events (Assistant.agda), with completeness.
data ATag : Set where
  a-edit a-adjust a-fail a-check a-answer : ATag

aTagText : ATag → String
aTagText a-edit   = "edit:"
aTagText a-adjust = "adjust:"
aTagText a-fail   = "fail"
aTagText a-check  = "check"
aTagText a-answer = "answer"

allATags : List ATag
allATags = a-edit ∷ a-adjust ∷ a-fail ∷ a-check ∷ a-answer ∷ []

allATags-complete : ∀ x → x ∈ allATags
allATags-complete a-edit   = here refl
allATags-complete a-adjust = there (here refl)
allATags-complete a-fail   = there (there (here refl))
allATags-complete a-check  = there (there (there (here refl)))
allATags-complete a-answer = there (there (there (there (here refl))))

-- Every assistant event has a tag (adding an Event constructor fails here).
aTagOf : A.Event → ATag
aTagOf (A.edit _)   = a-edit
aTagOf (A.adjust _) = a-adjust
aTagOf A.fail       = a-fail
aTagOf A.check      = a-check
aTagOf A.answer     = a-answer

aEventP : List Char → Maybe A.Event
aEventP ('e' ∷ 'd' ∷ 'i' ∷ 't' ∷ ':' ∷ l)             = just (A.edit (fromList l))
aEventP ('a' ∷ 'd' ∷ 'j' ∷ 'u' ∷ 's' ∷ 't' ∷ ':' ∷ l) = just (A.adjust (fromList l))
aEventP ('f' ∷ 'a' ∷ 'i' ∷ 'l' ∷ [])                  = just A.fail
aEventP ('c' ∷ 'h' ∷ 'e' ∷ 'c' ∷ 'k' ∷ [])            = just A.check
aEventP ('a' ∷ 'n' ∷ 's' ∷ 'w' ∷ 'e' ∷ 'r' ∷ [])      = just A.answer
aEventP _                                              = nothing

all? : ∀ {A : Set} → (List Char → Maybe A) → List (List Char) → Maybe (List A)
all? f []       = just []
all? f (w ∷ ws) with f w | all? f ws
... | just a  | just as = just (a ∷ as)
... | _       | _       = nothing

------------------------------------------------------------------------
-- Printing.

quoted : String → String
quoted s = "\"" ++ s ++ "\""

boolText : Bool → String
boolText true  = "true"
boolText false = "false"

bitsText : List Bool → String
bitsText bs = fromList (map (λ { true → '1' ; false → '0' }) bs)

selText : Sel → String
selText whole     = "{\"sel\":\"whole\"}"
selText (area bs) = "{\"sel\":\"" ++ bitsText bs ++ "\"}"

strings : List String → String
strings xs = "[" ++ intersperse "," (map quoted xs) ++ "]"

historyText : H.History → String
historyText h = "{\"done\":" ++ strings (H.doneOldestFirst h) ++ ",\"undone\":" ++ strings (H.undone h) ++ "}"

panelText : P.Panel → String
panelText p = "{\"open\":" ++ openText (P.current p) ++ ",\"pinned\":" ++ boolText (P.pinned p) ++ "}"
  where
  openText : Maybe String → String
  openText (just o) = quoted o
  openText nothing  = "null"

kindText : L.Kind → String
kindText L.pixels     = "pixels"
kindText L.text       = "text"
kindText L.adjustment = "adjustment"
kindText L.group      = "group"

locksText : L.Locks → String
locksText k = on (L.Locks.alpha k) "a" ++ on (L.Locks.image k) "p" ++
  on (L.Locks.position k) "m" ++ on (L.Locks.all k) "A"
  where
  on : Bool → String → String
  on true  c = c
  on false _ = "-"

layersText : L.Stack → ℕ → String
layersText st steps =
  "{\"ids\":[" ++ list (λ l → show (L.ident l)) ++
  "],\"visible\":[" ++ list (λ l → boolText (L.visible l)) ++
  "],\"kinds\":[" ++ list (λ l → quoted (kindText (L.kind l))) ++
  "],\"masked\":[" ++ list (λ l → boolText (L.masked l)) ++
  "],\"opacity\":[" ++ list (λ l → show (L.opacity l)) ++
  "],\"blend\":[" ++ list (λ l → show (L.blendIndex (L.blend l))) ++
  "],\"locks\":[" ++ list (λ l → quoted (locksText (L.lock l))) ++
  "],\"clipped\":[" ++ list (λ l → boolText (L.clipped l)) ++
  "],\"depth\":[" ++ list (λ l → show (L.depth l)) ++
  "],\"expanded\":[" ++ list (λ l → boolText (L.expanded l)) ++
  "],\"bits\":[" ++ list (λ l → show (bitsNum (L.bits l))) ++
  "],\"styles\":[" ++ list (λ l → show (L.styles l)) ++
  "],\"active\":" ++ show (L.active st) ++ ",\"steps\":" ++ show steps ++ "}"
  where
  list : (L.Layer → String) → String
  list f = intersperse "," (map f (L.layers st))

assistantText : A.State → String
assistantText s =
  "{\"record\":" ++ strings (A.steps s) ++
  ",\"pending\":" ++ boolText (A.pending s) ++
  ",\"answered\":" ++ boolText (A.answered s) ++ "}"

err : String → String
err e = "{\"error\":\"" ++ e ++ "\"}"

panelRun : P.Panel → List P.Event → P.Panel
panelRun p []       = p
panelRun p (e ∷ es) = panelRun (P.step p e) es

------------------------------------------------------------------------
-- The query evaluator.

dispatch : List (List Char) → String
dispatch (('v' ∷ 'o' ∷ 'c' ∷ 'a' ∷ 'b' ∷ []) ∷ []) =
  "{\"modes\":" ++ strings (map modeText allModes) ++
  ",\"history_events\":" ++ strings (map hTagText allHTags) ++
  ",\"panel_events\":" ++ strings (map pTagText allPTags) ++
  ",\"layer_events\":" ++ strings (map lTagText allLTags) ++
  ",\"assistant_events\":" ++ strings (map aTagText allATags) ++ "}"
dispatch (('c' ∷ 'o' ∷ 'm' ∷ 'b' ∷ 'i' ∷ 'n' ∷ 'e' ∷ []) ∷ s ∷ m ∷ b ∷ []) with selP s | modeP (fromList m) | bitsP b
... | just sel | just mode | just bits = selText (combine sel mode bits)
... | _        | _         | _         = err "BadCombine"
dispatch (('i' ∷ 'n' ∷ 'v' ∷ 'e' ∷ 'r' ∷ 't' ∷ []) ∷ s ∷ []) with selP s
... | just sel = selText (invert sel)
... | nothing  = err "BadSelection"
dispatch (('h' ∷ 'i' ∷ 's' ∷ 't' ∷ 'o' ∷ 'r' ∷ 'y' ∷ []) ∷ es) with all? hEventP es
... | just evs = historyText (H.replay evs)
... | nothing  = err "BadEvent"
dispatch (('p' ∷ 'a' ∷ 'n' ∷ 'e' ∷ 'l' ∷ []) ∷ pin ∷ es) with all? pEventP es | pin
... | just evs | '1' ∷ [] = panelText (panelRun (P.panel nothing true) evs)
... | just evs | '0' ∷ [] = panelText (panelRun (P.panel nothing false) evs)
... | _        | _        = err "BadPanel"
dispatch (('l' ∷ 'a' ∷ 'y' ∷ 'e' ∷ 'r' ∷ 's' ∷ []) ∷ es) with all? lEventP es
... | just evs = layersText (L.replay L.fresh evs) (L.stepsTaken L.fresh evs)
... | nothing  = err "BadLayerEvent"
dispatch (('a' ∷ 's' ∷ 's' ∷ 'i' ∷ 's' ∷ 't' ∷ 'a' ∷ 'n' ∷ 't' ∷ []) ∷ es) with all? aEventP es
... | just evs = assistantText (A.replay A.start evs)
... | nothing  = err "BadAssistantEvent"
dispatch _ = err "UnknownQuery"

evaluate : String → String
evaluate line = dispatch (words (toList line))
