{-# OPTIONS --safe #-}
-- The assistant's request loop: what it may answer, and what its answer
-- records. Requirements: docs/requirements/assistant.md (AS-6, AS-20,
-- AS-112).
--
-- Asked by the product owner (2026-10-13): the assistant takes part in
-- editing (removes and adds things) and checks its work. Two rules are
-- worth stating formally, because a silent mistake there is the QA
-- finding that started this: an edit that was never looked at (
-- ), and an answer that claims what was not done.
--
-- Not modeled: which tool a request should use (a judgment of the
-- model's, guided by the system prompt), the pictures, the words.
module Assistant where

open import Data.Bool.Base using (Bool; true; false; not; _∧_; if_then_else_)
open import Data.List.Base using (List; []; _∷_; _++_; length)
open import Data.String.Base using (String)
open import Relation.Binary.PropositionalEquality using (_≡_; refl)

data Event : Set where
  -- A content edit succeeded (remove_object, generate), named as in
  -- History: it must be checked before the answer (AS-20).
  edit   : String → Event
  -- Any other successful step (an adjustment, a selection, a layer
  -- command, an undo), named as in History: recorded, not checked (AS-22).
  adjust : String → Event
  -- A tool call failed, or changed nothing: nothing to record.
  fail   : Event
  -- The editor showed the assistant the changed area (AS-20).
  check  : Event
  -- The model answered in words, without calling a tool.
  answer : Event
  -- AS-112: the person's spoken words were put into the input box. They
  -- are read there before anything is sent: hearing is not a request.
  heard  : Event

record State : Set where
  constructor state
  field
    -- A content edit waits for its check.
    pending  : Bool
    -- The steps made, oldest first (AS-6).
    steps    : List String
    -- The answer was accepted.
    answered : Bool

open State public

start : State
start = state false [] false

step : State → Event → State
step (state p r a) (edit l)   = state true (r ++ (l ∷ [])) a
step (state p r a) (adjust l) = state p (r ++ (l ∷ [])) a
step (state p r a) fail       = state p r a
step (state p r a) check      = state false r a
-- AS-20: an answer while a check is pending is not accepted; the loop
-- makes the check and asks again.
step (state true  r a) answer = state true r a
step (state false r a) answer = state false r true
step s heard                  = s

replay : State → List Event → State
replay s []       = s
replay s (e ∷ es) = replay (step s e) es

------------------------------------------------------------------------
-- Laws.

-- AS-20: no answer is accepted while a check is pending.
answer-waits : ∀ r a → step (state true r a) answer ≡ state true r a
answer-waits r a = refl

-- Once checked, the answer is accepted.
checked-answers : ∀ r a → step (step (state true r a) check) answer ≡ state false r true
checked-answers r a = refl

-- AS-6: the record grows by exactly the successful edits and nothing else.
edit-recorded : ∀ p r a l → steps (step (state p r a) (edit l)) ≡ r ++ (l ∷ [])
edit-recorded p r a l = refl

adjust-recorded : ∀ p r a l → steps (step (state p r a) (adjust l)) ≡ r ++ (l ∷ [])
adjust-recorded p r a l = refl

fail-not-recorded : ∀ s → steps (step s fail) ≡ steps s
fail-not-recorded (state p r a) = refl

check-not-recorded : ∀ s → steps (step s check) ≡ steps s
check-not-recorded (state p r a) = refl

answer-not-recorded : ∀ s → steps (step s answer) ≡ steps s
answer-not-recorded (state true r a)  = refl
answer-not-recorded (state false r a) = refl

-- An accepted answer never has a check pending (AS-20): once answered,
-- the state says so and nothing is pending.
answered-not-pending : ∀ r a → pending (step (state false r a) answer) ≡ false
answered-not-pending r a = refl

-- AS-112: hearing changes nothing in the loop: no step is recorded, a
-- pending check stays pending, and nothing is answered.
heard-changes-nothing : ∀ s → step s heard ≡ s
heard-changes-nothing s = refl
