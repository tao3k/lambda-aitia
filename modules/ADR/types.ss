;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

(import (only-in :clan/poo/object .get .ref .slot? .cc compute-precedence-list! object?)
        (only-in :clan/poo/type define-type Type. element? Record)
        :std/list/list
        (only-in :tao3k/agentic-ai-lab/modules/governance/types
                 agentic-ai-lab-governance-profile?))

(export ADR-profile?
        ADR-text? ADR-date? ADR-status? ADR-link-relation?
        ADR-option-disposition? ADR-consequence-sentiment?
        +ADR-statuses+ +ADR-link-relations+
        ADRLink ADROption ADRConsequence ADRRecord
        ADR-link? ADR-option? ADR-consequence? ADR-record?
        ADR-record-valid? ADRScopeContract)

;;; Module scope admission is independent of ADR acceptance or effect authority.
(define-type (ADRScopeContract @ Type.)
  identity: 'ADR/scope
  .element?:
  (lambda (value)
    (and (object? value)
         (.slot? value 'profile) (ADR-profile? (.ref value 'profile))
         (every (lambda (slot)
                  (and (.slot? value slot) (procedure? (.ref value slot))))
                '(profile? record option link consequence record? record-valid?
                  transition supersede canonical assurance-decision decision?)))))

(def +ADR-statuses+ '(proposed accepted rejected deprecated superseded))
(def +ADR-link-relations+
  '(supersedes superseded-by amends amended-by relates-to
    refines-rfc implements-rfc))

(def (ADR-text? value) => :boolean
  (if (and (string? value) (> (string-length value) 0)) #t #f))
(def (ADR-date? value) => :boolean
  (if (and (string? value)
           (= (string-length value) 10)
           (char=? (string-ref value 4) #\-)
           (char=? (string-ref value 7) #\-)
           (every char-numeric?
                  (map (lambda (index) (string-ref value index))
                       '(0 1 2 3 5 6 8 9))))
    #t #f))
(def (ADR-status? value) => :boolean
  (if (memq value +ADR-statuses+) #t #f))
(def (ADR-link-relation? value) => :boolean
  (if (memq value +ADR-link-relations+) #t #f))
(def (ADR-option-disposition? value) => :boolean
  (if (memq value '(undecided chosen rejected)) #t #f))
(def (ADR-consequence-sentiment? value) => :boolean
  (if (memq value '(positive negative neutral)) #t #f))

;;; Pure schema construction: no CLOS class registry or parent mutation.
(def (ADR-record-type (identity : :symbol) direct-slots: (fields '()))
  (.cc (apply Record (apply append fields)) identity: identity))
(def (ADR-type-member? descriptor value) => :boolean
  (if (and (object? value)
           (memq (.get descriptor proto) (compute-precedence-list! value))
           (element? descriptor value))
    #t #f))

(def (text-slot (name : :symbol))
  (list (make-keyword name) (list (.cc Type. sexp: name '.element? ADR-text?))))
(def (predicate-slot (name : :symbol) (predicate : :procedure))
  (list (make-keyword name) (list (.cc Type. sexp: name '.element? predicate))))
(def (ADR-text-list? input-values) => :boolean
  (if (and (list? input-values) (every ADR-text? input-values)) #t #f))

(def ADRLink
  (ADR-record-type 'aitia/ADR-link
    direct-slots:
    (list (predicate-slot 'relation ADR-link-relation?)
          (text-slot 'target))))

(def ADROption
  (ADR-record-type 'aitia/ADR-option
    direct-slots:
    (list (text-slot 'identity)
          (text-slot 'title)
          (text-slot 'description)
          (predicate-slot 'disposition ADR-option-disposition?)
          (predicate-slot 'pros ADR-text-list?)
          (predicate-slot 'cons ADR-text-list?))))

(def ADRConsequence
  (ADR-record-type 'aitia/ADR-consequence
    direct-slots:
    (list (predicate-slot 'sentiment ADR-consequence-sentiment?)
          (text-slot 'statement))))

(def (ADR-link-list? input-values) => :boolean
  (if (and (list? input-values) (every ADR-link? input-values)) #t #f))
(def (ADR-option-list? input-values) => :boolean
  (if (and (list? input-values) (every ADR-option? input-values)) #t #f))
(def (ADR-consequence-list? input-values) => :boolean
  (if (and (list? input-values) (every ADR-consequence? input-values)) #t #f))

(def ADRRecord
  (ADR-record-type 'aitia/ADR-record
    direct-slots:
    (list (text-slot 'identity)
          (text-slot 'title)
          (predicate-slot 'status ADR-status?)
          (predicate-slot 'date ADR-date?)
          (text-slot 'revision)
          (text-slot 'context)
          (text-slot 'decision)
          (predicate-slot 'decision-drivers ADR-text-list?)
          (predicate-slot 'considered-options ADR-option-list?)
          (predicate-slot 'consequences ADR-consequence-list?)
          (predicate-slot 'confirmation ADR-text-list?)
          (predicate-slot 'decision-makers ADR-text-list?)
          (predicate-slot 'consulted ADR-text-list?)
          (predicate-slot 'informed ADR-text-list?)
          (predicate-slot 'links ADR-link-list?))))

(def (ADR-link? value) => :boolean (ADR-type-member? ADRLink value))
(def (ADR-option? value) => :boolean (ADR-type-member? ADROption value))
(def (ADR-consequence? value) => :boolean (ADR-type-member? ADRConsequence value))
(def (ADR-record? value) => :boolean (ADR-type-member? ADRRecord value))

(def (unique-by? (projection : :procedure) (input-values :~ list?)) => :boolean
  (if (length=? input-values
                (delete-duplicates/hash input-values key: projection))
    #t #f))
(def (link-key (link :~ object?))
  (cons (.get link relation) (.get link target)))
(def (links-contain? (record :~ object?) (relation : :symbol)) => :boolean
  (if (any (lambda (link) (eq? (.get link relation) relation))
           (.get record links))
    #t #f))
(def (chosen-option-count (record :~ object?))
  (length
   (filter (lambda (option)
             (eq? (.get option disposition) 'chosen))
           (.get record considered-options))))
(def (no-self-links? (record :~ object?)) => :boolean
  (if (every (lambda (link)
               (not (string=? (.get record identity) (.get link target))))
             (.get record links))
    #t #f))

;;; Structural validity is nominal; semantic validity also enforces the MADR
;;; decision core and lifecycle constraints used by Aitia.
(def (ADR-record-valid? record) => :boolean
  (if (and (ADR-record? record)
           (pair? (.get record decision-drivers))
           (pair? (.get record considered-options))
           (unique-by? (lambda (option) (.get option identity))
                       (.get record considered-options))
           (unique-by? link-key (.get record links))
           (no-self-links? record)
           (let ((status (.get record status))
                 (chosen (chosen-option-count record)))
             (case status
               ((proposed) (<= chosen 1))
               ((rejected) (= chosen 0))
               ((accepted deprecated)
                (and (= chosen 1)
                     (pair? (.get record consequences))
                     (pair? (.get record decision-makers))))
               ((superseded)
                (and (= chosen 1)
                     (pair? (.ref record 'consequences))
                     (pair? (.ref record 'decision-makers))
                     (links-contain? record 'superseded-by)))
               (else #f))))
    #t #f))

(def (ADR-profile? value) => :boolean
  (if (and (agentic-ai-lab-governance-profile? value)
           (.slot? value 'module-family)
           (eq? (.ref value 'module-family) 'ADR))
    #t #f))
