;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Aitia owns software-design meaning; Agentic AI Lab owns graph traversal and
;;; runtime authority. This is an inert declaration-level replacement check.
(import (only-in :clan/poo/type validate)
        (only-in :clan/poo/object .o .ref)
        (only-in :gerbil/core list-sort)
        :std/list/list
        "types.ss")

(export SdlcDesignClause SdlcDesignVariation SdlcDesignContract
        sdlc-design-clause? sdlc-design-variation? sdlc-design-contract?
        sdlc-design-assumption sdlc-design-guarantee
        sdlc-design-variation sdlc-design-contract
        make-sdlc-design-contract-digester
        sdlc-design-replacement-review)

(def (text-list? input-values) => :boolean
  (if (and (list? input-values) (every sdlc-text? input-values)
           (= (length input-values) (length (delete-duplicates/hash input-values))))
    #t #f))
(def (nonempty-text-list? input-values) => :boolean
  (if (and (text-list? input-values) (pair? input-values)) #t #f))
(def (identified-list? input-values (predicate : :procedure)) => :boolean
  (if (and (list? input-values) (every predicate input-values)
           (let (ids (map (lambda (value) (.ref value 'identity)) input-values))
             (= (length ids) (length (delete-duplicates/hash ids)))))
    #t #f))
(def (clause-list? (kind : :symbol))
  (lambda (input-values)
    (and (identified-list? input-values sdlc-design-clause?)
         (every (lambda (value) (eq? (.ref value 'kind) kind)) input-values))))
(def (variation-list? input-values) => :boolean
  (identified-list? input-values sdlc-design-variation?))
(def (slot (name : :symbol) (predicate : :procedure))
  (sdlc-record-field name type-predicate: predicate))

(def SdlcDesignClause
  (sdlc-record-type 'sdlc/design-clause
    direct-slots:
    (list (slot 'identity sdlc-text?) (slot 'revision sdlc-text?)
          (slot 'kind (lambda (value) (if (memq value '(assumption guarantee)) #t #f)))
          (slot 'statement sdlc-text?))))
(def SdlcDesignVariation
  (sdlc-record-type 'sdlc/design-variation
    direct-slots:
    (list (slot 'identity sdlc-text?) (slot 'revision sdlc-text?)
          (slot 'affects-guarantees nonempty-text-list?))))
(def SdlcDesignContract
  (sdlc-record-type 'sdlc/design-contract
    direct-slots:
    (list (slot 'identity sdlc-text?) (slot 'revision sdlc-text?)
          (slot 'decision sdlc-text?)
          (slot 'responsibilities text-list?)
          (slot 'owned-state text-list?)
          (slot 'allowed-effects text-list?)
          (slot 'assumptions (clause-list? 'assumption))
          (slot 'guarantees (clause-list? 'guarantee))
          (slot 'variations variation-list?))))

(def (sdlc-design-clause? value) => :boolean
  (if (sdlc-record? SdlcDesignClause value) #t #f))
(def (sdlc-design-variation? value) => :boolean
  (if (sdlc-record? SdlcDesignVariation value) #t #f))
(def (sdlc-design-contract? value) => :boolean
  (if (and (sdlc-record? SdlcDesignContract value)
           (pair? (.ref value 'responsibilities))
           (pair? (.ref value 'guarantees))
           (let (guarantees (map (lambda (clause) (.ref clause 'identity))
                                (.ref value 'guarantees)))
             (every (lambda (variation)
                      (every (lambda (id) (member id guarantees))
                             (.ref variation 'affects-guarantees)))
                    (.ref value 'variations))))
    #t #f))

(def (design-clause (kind-value : :symbol) id revision-value statement-value)
  (validate
   SdlcDesignClause
   (.o (:: @ (.ref SdlcDesignClause 'proto))
       identity: id revision: revision-value kind: kind-value
       statement: statement-value)))
(def (sdlc-design-assumption id revision-value statement-value)
  (design-clause 'assumption id revision-value statement-value))
(def (sdlc-design-guarantee id revision-value statement-value)
  (design-clause 'guarantee id revision-value statement-value))
(def (sdlc-design-variation id revision-value affected-guarantees)
  (validate
   SdlcDesignVariation
   (.o (:: @ (.ref SdlcDesignVariation 'proto))
       identity: id revision: revision-value
       affects-guarantees: affected-guarantees)))
(def (sdlc-design-contract id revision-value decision-value responsibility-values
                           owned-state-values effect-values assumption-values
                           guarantee-values variation-values)
  (let (value
        (validate
         SdlcDesignContract
         (.o (:: @ (.ref SdlcDesignContract 'proto))
             identity: id revision: revision-value decision: decision-value
             responsibilities: responsibility-values
             owned-state: owned-state-values
             allowed-effects: effect-values assumptions: assumption-values
             guarantees: guarantee-values variations: variation-values)))
    (unless (sdlc-design-contract? value)
      (error "design contract lacks a responsibility or guarantee, or a variation references an undeclared guarantee" id))
    value))

(def (ordered-ids (input-values :~ list?))
  (list-sort string<? (delete-duplicates/hash input-values)))
(def (clause-key value) => :list
  (list (.ref value 'identity) (.ref value 'revision)
        (.ref value 'kind) (.ref value 'statement)))
(def (variation-key value) => :list
  (list (.ref value 'identity) (.ref value 'revision)
        (ordered-ids (.ref value 'affects-guarantees))))
(def (ordered-keys (input-values :~ list?) (key : :procedure))
  (list-sort (lambda (left right) (string<? (car left) (car right)))
             (map key input-values)))
(def (contract-body value) => :list
  (list (.ref value 'decision)
        (ordered-ids (.ref value 'responsibilities))
        (ordered-ids (.ref value 'owned-state))
        (ordered-ids (.ref value 'allowed-effects))
        (ordered-keys (.ref value 'assumptions) clause-key)
        (ordered-keys (.ref value 'guarantees) clause-key)
        (ordered-keys (.ref value 'variations) variation-key)))
(def (make-sdlc-design-contract-digester (digest : :procedure))
  (lambda (value)
    (unless (sdlc-design-contract? value)
      (error "invalid design contract for digest"))
    (digest
     (list 'lambda-aitia.sdlc-design-contract
           (.ref value 'identity) (.ref value 'revision)
           (contract-body value)))))
(def (changed-ids (old-values :~ list?) (new-values :~ list?) (key : :procedure))
  (ordered-ids
   (append
    (map (lambda (value) (.ref value 'identity))
         (filter (lambda (value) (not (member (key value) (map key new-values))))
                 old-values))
    (map (lambda (value) (.ref value 'identity))
         (filter (lambda (value) (not (member (key value) (map key old-values))))
                 new-values)))))
(def (subset? (left :~ list?) (right :~ list?)) => :boolean
  (if (every (lambda (value) (member value right)) left) #t #f))
(def (clause-subset? (left :~ list?) (right :~ list?)) => :boolean
  (subset? (map clause-key left) (map clause-key right)))
(def (variation-affected (input-values :~ list?) (ids :~ list?))
  (concatenate
   (map (lambda (variation)
          (if (member (.ref variation 'identity) ids)
            (.ref variation 'affects-guarantees) '()))
        input-values)))

;;; Exact clause equality is the only declaration-level entailment admitted:
;;; old assumptions must cover every new assumption, while new guarantees
;;; must retain every old guarantee. No textual/logical equivalence is inferred.
;;; Selected guarantees are re-verification requests, never admitted evidence.
(def (sdlc-design-replacement-review old new)
  (unless (and (sdlc-design-contract? old)
               (sdlc-design-contract? new)
               (equal? (.ref old 'identity) (.ref new 'identity)))
    (error "design replacement requires two valid versions of one contract"))
  (when (and (equal? (.ref old 'revision) (.ref new 'revision))
             (not (equal? (contract-body old) (contract-body new))))
    (error "design declaration changed without a revision change"))
  (let* ((old-assumptions (.ref old 'assumptions))
         (new-assumptions (.ref new 'assumptions))
         (old-guarantees (.ref old 'guarantees))
         (new-guarantees (.ref new 'guarantees))
         (changed-assumptions
          (changed-ids old-assumptions new-assumptions clause-key))
         (changed-guarantees
          (changed-ids old-guarantees new-guarantees clause-key))
         (changed-variations
          (changed-ids (.ref old 'variations) (.ref new 'variations)
                       variation-key))
         (responsibilities-changed?
          (not (equal? (ordered-ids (.ref old 'responsibilities))
                       (ordered-ids (.ref new 'responsibilities)))))
         (state-changed?
          (not (equal? (ordered-ids (.ref old 'owned-state))
                       (ordered-ids (.ref new 'owned-state)))))
         (effects-changed?
          (not (equal? (ordered-ids (.ref old 'allowed-effects))
                       (ordered-ids (.ref new 'allowed-effects)))))
         (decision-changed?
          (not (equal? (.ref old 'decision) (.ref new 'decision))))
         (all-guarantees
          (ordered-ids (append (map (lambda (v) (.ref v 'identity)) old-guarantees)
                               (map (lambda (v) (.ref v 'identity)) new-guarantees))))
         (broad-change?
          (or (pair? changed-assumptions) responsibilities-changed?
              state-changed? effects-changed? decision-changed?))
         (affected
          (ordered-ids
           (if broad-change?
             all-guarantees
             (append changed-guarantees
                     (variation-affected (.ref old 'variations)
                                         changed-variations)
                     (variation-affected (.ref new 'variations)
                                         changed-variations)))))
         (blocker-values
          (append
           (if (clause-subset? new-assumptions old-assumptions) '()
             '(stronger-or-changed-assumption))
           (if (clause-subset? old-guarantees new-guarantees) '()
             '(weaker-or-changed-guarantee))
           (if (subset? (.ref new 'allowed-effects) (.ref old 'allowed-effects))
             '() '(new-effect))
           (if responsibilities-changed? '(responsibility-changed) '())
           (if state-changed? '(state-ownership-changed) '())
           (if decision-changed? '(decision-changed) '())
           (if (pair? changed-variations) '(variation-changed) '()))))
    (.o kind: 'sdlc.design-replacement-review
        contract: (.ref old 'identity)
        from-revision: (.ref old 'revision)
        to-revision: (.ref new 'revision)
        declared-substitutable?: (null? blocker-values)
        blockers: blocker-values
        changed-identities:
        (ordered-ids
         (append changed-assumptions changed-guarantees changed-variations
                 (if (or responsibilities-changed? state-changed? effects-changed?
                         decision-changed?
                         (and (not (equal? (.ref old 'revision)
                                           (.ref new 'revision)))
                              (equal? (contract-body old)
                                      (contract-body new))))
                   (list (.ref old 'identity)) '())))
        recheck-guarantees:
        (if (and (not (equal? (.ref old 'revision) (.ref new 'revision)))
                 (equal? (contract-body old) (contract-body new)))
          all-guarantees affected)
        evidence-admitted?: #f
        release-authorized?: #f
        runtime-executed?: #f)))
