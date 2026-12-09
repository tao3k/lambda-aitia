;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

(import (only-in :clan/poo/object .o .ref .slot? .cc compute-precedence-list! object?)
        (only-in :clan/poo/type define-type Type. element? Record)
        :std/list/list)

(export assurance-invalidation-receipt-record AssuranceScopeContract assurance-text? assurance-digest?
        assurance-node-kind? assurance-state? assurance-relation-plane?
        assurance-relation-kind? assurance-relation-kind-plane
        assurance-modality? assurance-evidence-kind?
        +assurance-node-kinds+ +assurance-states+
        +assurance-relation-planes+ +assurance-modalities+
        +assurance-evidence-kinds+
        AssuranceNode AssuranceArtifact AssuranceClaim AssuranceAssumption
        AssuranceObservation AssuranceEvent AssuranceAction
        AssuranceObligation AssuranceEvidence AssuranceCounterexample
        AssuranceFinding AssuranceDecision AssuranceEffect
        AssuranceRelation AssuranceSnapshot
        AssuranceReplacementRequirement AssuranceReplacementDerivation
        AssuranceReplacementDeclarationReceipt
        AssuranceVerificationPolicy AssuranceVerificationRequest
        AssuranceVerificationPlan AssuranceVerifierCandidate
        AssuranceVerifierChoice AssuranceVerifierChoiceReceipt
        AssuranceVerifierInput AssuranceVerifierOutcome
        AssuranceEvidenceAdmissionReceipt AssuranceVerificationSubject
        AssuranceRequiredSupport AssessmentRequiredSupport AssuranceSupportWitness
        AssuranceAssumptionAssessment
        AssuranceChallengeAssessment
        AssuranceResidualDisposition
        AssuranceDecisionPreflight
        AssuranceCompositionRequirement AssuranceCompositionDerivation
        make-assurance-invalidation-receipt-record
        assurance-node? assurance-artifact? assurance-claim?
        assurance-assumption? assurance-observation? assurance-event?
        assurance-action? assurance-obligation? assurance-evidence?
        assurance-counterexample? assurance-finding? assurance-decision?
        assurance-effect? assurance-relation? assurance-snapshot?
        assurance-replacement-requirement?
        assurance-replacement-derivation?
        assurance-replacement-declaration-receipt?
        assurance-invalidation-receipt? assurance-invalidation-receipt-ref
        assurance-verification-policy? assurance-verification-request?
        assurance-verification-plan? assurance-verifier-candidate?
        assurance-verifier-choice? assurance-verifier-choice-receipt?
        assurance-verifier-input? assurance-verifier-outcome?
        assurance-evidence-admission-receipt?
        assurance-required-support? assessment-required-support?
        assurance-decision-preflight?
        assurance-verification-subject?
        assurance-composition-requirement?
        assurance-composition-derivation?)

(define-type (AssuranceScopeContract @ Type.)
  identity: 'assurance/scope
  .element?:
  (lambda (value)
    (and (object? value)
         (.slot? value 'policy)
         (every (lambda (name)
                  (and (.slot? value name) (procedure? (.ref value name))))
                '(artifact claim obligation evidence decision decision? digest
                  snapshot snapshot-canonical? invalidate plan-verification
                  verification-host host-admit)))))

(def +assurance-node-kinds+
  '(artifact claim assumption observation event action obligation evidence
    counterexample finding decision effect))
(def +assurance-states+
  '(supported violated unknown stale conflicted hypothesized counterfactual
    not-applicable))
(def +assurance-relation-planes+
  '(provenance structural causal assurance authority))
(def +assurance-modalities+
  '(observed declared derived hypothesized counterfactual))
(def +assurance-evidence-kinds+
  '(proof model-check replay unit-test integration-test native-test
    static-analysis authorization-differential human-review))

(def +assurance-relation-kind-planes+
  '((derived-from . provenance)
    (generated-by . provenance)
    (cites . provenance)
    (used . provenance)
    (depends-on . structural)
    (composes . structural)
    (implements . structural)
    (tests . structural)
    (refines . structural)
    (precedes . causal)
    (causal-parent . causal)
    (enables . causal)
    (prevents . causal)
    (supports . assurance)
    (discharges . assurance)
    (defeats . assurance)
    (invalidates . assurance)
    (authorizes . authority)
    (denies . authority)
    (requires-review . authority)))

(def (assurance-text? value) => :boolean
  (if (and (string? value) (> (string-length value) 0)) #t #f))
(def (assurance-digest? value) => :boolean
  (if (and (string? value)
           (= (string-length value) 71)
           (string=? (substring value 0 7) "sha256:")
           (every (lambda (character)
                    (or (char<=? #\0 character #\9)
                        (char<=? #\a character #\f)))
                  (string->list (substring value 7 71))))
    #t #f))
(def (assurance-node-kind? value) => :boolean
  (if (memq value +assurance-node-kinds+) #t #f))
(def (assurance-state? value) => :boolean
  (if (memq value +assurance-states+) #t #f))
(def (assurance-relation-plane? value) => :boolean
  (if (memq value +assurance-relation-planes+) #t #f))
(def (assurance-modality? value) => :boolean
  (if (memq value +assurance-modalities+) #t #f))
(def (assurance-evidence-kind? value) => :boolean
  (if (memq value +assurance-evidence-kinds+) #t #f))
(def (assurance-relation-kind-plane value)
  (let ((entry (assq value +assurance-relation-kind-planes+)))
    (and entry (cdr entry))))
(def (assurance-relation-kind? value) => :boolean
  (if (assurance-relation-kind-plane value) #t #f))

;;; Pure schema construction: no CLOS class registry or parent mutation.
(def (assurance-record-type (identity : :symbol) direct-slots: (fields :~ list? := '()))
  (.cc (apply Record (apply append fields)) identity: identity))
(def (assurance-record? (descriptor :~ object?) value) => :boolean
  (if (and (object? value)
           (memq (.ref descriptor 'proto) (compute-precedence-list! value))
           (element? descriptor value))
    #t #f))

(def (text-slot (name : :symbol))
  (list (make-keyword name) (list (.cc Type. sexp: name '.element? assurance-text?))))
(def (enum-slot (name : :symbol) (predicate : :procedure))
  (list (make-keyword name) (list (.cc Type. sexp: name '.element? predicate))))
(def (maybe-text? value) => :boolean
  (if (or (not value) (assurance-text? value)) #t #f))
(def (maybe-digest? value) => :boolean
  (if (or (not value) (assurance-digest? value)) #t #f))
(def (text-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-text? input-values)) #t #f))
(def (symbol-list? input-values) => :boolean
  (if (and (list? input-values) (every symbol? input-values)) #t #f))
(def (evidence-kind-list? input-values) => :boolean
  (if (and (list? input-values) (pair? input-values)
           (every assurance-evidence-kind? input-values))
    #t #f))
(def (verifier-choice-reason? value) => :boolean
  (if (memq value '(chosen request-blocked evidence-kind-unsupported
                    capability-mismatch lower-priority))
    #t #f))
(def (composition-blocker? value) => :boolean
  (if (or (not value)
          (memq value '(conflicted-snapshot unresolved-frontier
                        invalid-composition-claim insufficient-components
                        invalid-component-claim missing-direct-obligation
                        stale-direct-obligation)))
    #t #f))
(def (verification-blocker? value) => :boolean
  (if (or (not value)
          (memq value '(conflicted-snapshot unresolved-frontier
                        capability-unavailable stale-obligation
                        dependency-unplanned dependency-blocked
                        dependency-cycle)))
    #t #f))
(def (replacement-blocker? value) => :boolean
  (if (or (not value)
          (memq value '(source-conflicted source-unresolved change-unresolved
                        stale-source
                        target-unchanged target-conflicted target-unresolved
                        target-identity-changed graph-changed
                        policy-changed claim-missing claim-changed)))
    #t #f))
(def (replacement-declaration-blocker? value) => :boolean
  (if (or (not value)
          (memq value '(derivation-mismatch source-requirement-missing
                        source-requirement-blocked target-frontier
                        candidate-missing candidate-not-fresh candidate-not-unbound
                        candidate-not-unknown candidate-claim-mismatch
                        candidate-subject-mismatch candidate-scope-mismatch
                        claim-not-declared support-link-missing
                        support-link-hypothetical)))
    #t #f))
(def (revision-bindings? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (binding)
                    (and (pair? binding)
                         (assurance-text? (car binding))
                         (assurance-text? (cdr binding))))
                  input-values))
    #t #f))
(def (witness-list? input-values) => :boolean
  (if (and (list? input-values) (every text-list? input-values)) #t #f))
(def (invalidation-trajectories? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (entry)
                    (and (list? entry)
                         (= (length entry) 3)
                         (assurance-text? (car entry))
                         (text-list? (cadr entry))
                         (text-list? (caddr entry))))
                  input-values))
    #t #f))
(def (nonnegative-integer? value) => :boolean
  (if (and (integer? value) (>= value 0)) #t #f))
(def (one-of (allowed :~ list?))
  (lambda (value) (if (memq value allowed) #t #f)))

(def (node-slots)
  (list (text-slot 'identity)
        (enum-slot 'kind assurance-node-kind?)
        (text-slot 'revision)
        (enum-slot 'state assurance-state?)
        (enum-slot 'content-digest assurance-digest?)))
(def (node-type (identity : :symbol))
  (assurance-record-type identity direct-slots: (node-slots)))
(def AssuranceNode (node-type 'aitia/assurance-node))
(def (semantic-node-type (identity : :symbol) (slots :~ list?))
  (assurance-record-type identity direct-slots: (append (node-slots) slots)))
(def AssuranceArtifact
  (semantic-node-type
   'aitia/artifact
   (list (text-slot 'owner) (enum-slot 'media-kind symbol?)
         (enum-slot 'provenance text-list?))))
(def AssuranceClaim
  (semantic-node-type
   'aitia/claim
   (list (text-slot 'subject) (text-slot 'predicate)
         (enum-slot 'assumptions text-list?) (enum-slot 'defeaters text-list?)
         (enum-slot 'support-requirements text-list?) (text-slot 'scope)
         (text-slot 'valid-from) (enum-slot 'valid-until maybe-text?))))
(def AssuranceAssumption
  (semantic-node-type
   'aitia/assumption
   (list (text-slot 'owner) (text-slot 'scope) (text-slot 'review-policy)
         (enum-slot 'expires-at maybe-text?))))
(def AssuranceObservation
  (semantic-node-type
   'aitia/observation
   (list (text-slot 'subject) (text-slot 'source)
         (enum-slot 'clock-role symbol?)
         (enum-slot 'logical-position nonnegative-integer?))))
(def AssuranceEvent
  (semantic-node-type
   'aitia/event
   (list (text-slot 'subject) (enum-slot 'event-kind symbol?)
         (text-slot 'observation) (enum-slot 'payload-digest assurance-digest?)
         (enum-slot 'modality assurance-modality?)
         (enum-slot 'commitment-state (one-of '(proposed committed revoked)))
         (enum-slot 'causal-parents text-list?))))
(def AssuranceAction
  (semantic-node-type
   'aitia/action
   (list (text-slot 'subject) (enum-slot 'action-kind symbol?)
         (text-slot 'requested-by) (text-slot 'scope))))
(def AssuranceObligation
  (semantic-node-type
   'aitia/obligation
   (list (text-slot 'subject) (text-slot 'claim) (text-slot 'snapshot)
         (enum-slot 'snapshot-revision maybe-text?)
         (enum-slot 'snapshot-context-digest maybe-digest?)
         (enum-slot 'evidence-kind assurance-evidence-kind?)
         (enum-slot 'capability symbol?)
         (text-slot 'scope))))
(def AssuranceEvidence
  (semantic-node-type
   'aitia/evidence
   (list (text-slot 'producer) (text-slot 'tool) (text-slot 'tool-version)
         (enum-slot 'input-artifacts text-list?) (text-slot 'obligation)
         (text-slot 'subject) (text-slot 'scope) (text-slot 'valid-from)
         (enum-slot 'valid-until maybe-text?)
         (enum-slot 'admission-state
                    (one-of '(candidate admitted rejected stale))))))
(def AssuranceCounterexample
  (semantic-node-type
   'aitia/counterexample
   (list (text-slot 'subject) (text-slot 'challenges) (text-slot 'evidence)
         (enum-slot 'details-digest assurance-digest?))))
(def AssuranceFinding
  (semantic-node-type
   'aitia/finding
   (list (text-slot 'subject) (text-slot 'challenges) (text-slot 'evidence)
         (enum-slot 'finding-kind symbol?))))
(def AssuranceDecision
  (semantic-node-type
   'aitia/decision
   (list (text-slot 'subject) (text-slot 'snapshot) (text-slot 'policy)
         (text-slot 'authority)
         (enum-slot 'outcome (one-of '(allow deny review unknown))))))
(def AssuranceEffect
  (semantic-node-type
   'aitia/effect
   (list (text-slot 'subject) (text-slot 'decision)
         (enum-slot 'effect-kind symbol?)
         (enum-slot 'effect-state
                    (one-of '(requested blocked started completed failed revoked))))))

(def AssuranceRelation
  (assurance-record-type 'aitia/assurance-relation
    direct-slots:
    (list (text-slot 'identity)
          (enum-slot 'plane assurance-relation-plane?)
          (enum-slot 'relation assurance-relation-kind?)
          (text-slot 'source)
          (text-slot 'target)
          (enum-slot 'modality assurance-modality?))))

(def (node-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-node? input-values)) #t #f))
(def (relation-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-relation? input-values)) #t #f))
(def AssuranceSnapshot
  (assurance-record-type 'aitia/assurance-snapshot
    direct-slots:
    (list (text-slot 'identity)
          (text-slot 'revision)
          (text-slot 'graph-identity)
          (enum-slot 'source-revisions revision-bindings?)
          (enum-slot 'claim-revisions revision-bindings?)
          (text-slot 'fact-cut)
          (text-slot 'policy-identity)
          (text-slot 'policy-revision)
          (enum-slot 'evidence-identities text-list?)
          (enum-slot 'state assurance-state?)
          (enum-slot 'context-digest assurance-digest?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'nodes node-list?)
          (enum-slot 'relations relation-list?)
          (enum-slot 'unresolved text-list?)
          (enum-slot 'conflicts text-list?))))

;;; A derivation names questions requiring a fresh declaration; it does not
;;; construct, bind, discharge or authorize a replacement obligation.
(def AssuranceReplacementRequirement
  (assurance-record-type 'aitia/replacement-requirement
    direct-slots:
    (list (text-slot 'source-obligation)
          (text-slot 'source-revision)
          (text-slot 'claim)
          (text-slot 'subject)
          (enum-slot 'evidence-kind assurance-evidence-kind?)
          (enum-slot 'capability symbol?)
          (text-slot 'scope)
          (enum-slot 'blocker replacement-blocker?))))
(def (replacement-requirement-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-replacement-requirement? input-values)) #t #f))
(def AssuranceReplacementDerivation
  (assurance-record-type 'aitia/replacement-derivation
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.replacement-requirements")))
          (text-slot 'identity)
          (enum-slot 'source-snapshot-digest assurance-digest?)
          (enum-slot 'target-snapshot-digest assurance-digest?)
          (enum-slot 'changed text-list?)
          (enum-slot 'witnesses invalidation-trajectories?)
          (enum-slot 'unresolved text-list?)
          (enum-slot 'requirements replacement-requirement-list?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; A caller-authored target obligation is checked and bound, never invented.
;;; This receipt is inert even when its blocker is false.
(def AssuranceReplacementDeclarationReceipt
  (assurance-record-type 'aitia/replacement-declaration-receipt
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.replacement-declaration")))
          (text-slot 'identity)
          (enum-slot 'derivation-digest assurance-digest?)
          (enum-slot 'source-snapshot-digest assurance-digest?)
          (enum-slot 'draft-snapshot-digest assurance-digest?)
          (enum-slot 'final-snapshot-digest maybe-digest?)
          (text-slot 'source-obligation)
          (text-slot 'target-obligation)
          (enum-slot 'blocker replacement-declaration-blocker?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; Public planning values remain POO-native and contain no executable hook.
(def AssuranceVerificationPolicy
  (assurance-record-type 'aitia/verification-policy
    direct-slots:
    (list (text-slot 'identity)
          (text-slot 'revision)
          (enum-slot 'capabilities symbol-list?)
          (enum-slot 'planner-executes? (one-of '(#f)))
          (enum-slot 'grants-authority? (one-of '(#f))))))
(def AssuranceVerificationRequest
  (assurance-record-type 'aitia/verification-request
    direct-slots:
    (list (text-slot 'obligation-identity)
          (text-slot 'subject)
          (text-slot 'claim)
          (enum-slot 'snapshot-digest assurance-digest?)
          (enum-slot 'evidence-kind assurance-evidence-kind?)
          (enum-slot 'capability symbol?)
          (enum-slot 'dependencies text-list?)
          (enum-slot 'selected? boolean?)
          (enum-slot 'blocker verification-blocker?))))
(def (verification-request-list? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (value)
                    (assurance-verification-request? value))
                  input-values))
    #t #f))
(def AssuranceVerificationPlan
  (assurance-record-type 'aitia/verification-plan
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.planning-result")))
          (text-slot 'identity)
          (enum-slot 'snapshot-digest assurance-digest?)
          (text-slot 'policy-identity)
          (text-slot 'policy-revision)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'selected-obligations text-list?)
          (enum-slot 'blocked-obligations text-list?)
          (enum-slot 'changed text-list?)
          (enum-slot 'impacted text-list?)
          (enum-slot 'blocked-effects text-list?)
          (enum-slot 'cycle-path text-list?)
          (enum-slot 'cyclic-components witness-list?)
          (enum-slot 'witnesses invalidation-trajectories?)
          (enum-slot 'requests verification-request-list?)
          (enum-slot 'unresolved text-list?)
          (enum-slot 'conflicts text-list?)
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f)))
          (enum-slot 'runtime-executed? (one-of '(#f))))))

;;; These are declared candidates and inert explanation values, never adapter
;;; handles or execution receipts.
(def AssuranceVerifierCandidate
  (assurance-record-type 'aitia/verifier-candidate
    direct-slots:
    (list (text-slot 'identity)
          (text-slot 'revision)
          (enum-slot 'priority nonnegative-integer?)
          (enum-slot 'evidence-kinds evidence-kind-list?)
          (enum-slot 'capability symbol?))))
(def (verifier-candidate-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-verifier-candidate? input-values)) #t #f))
(def AssuranceVerifierChoice
  (assurance-record-type 'aitia/verifier-choice
    direct-slots:
    (list (text-slot 'obligation-identity)
          (text-slot 'candidate-identity)
          (enum-slot 'selected? boolean?)
          (enum-slot 'reason verifier-choice-reason?))))
(def (verifier-choice-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-verifier-choice? input-values)) #t #f))
(def AssuranceVerifierChoiceReceipt
  (assurance-record-type 'aitia/verifier-choice-receipt
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.verifier-choices")))
          (text-slot 'identity)
          (enum-slot 'plan-digest assurance-digest?)
          (enum-slot 'candidates verifier-candidate-list?)
          (enum-slot 'choices verifier-choice-list?)
          (enum-slot 'unassigned-obligations text-list?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; A reported tool result is not an admission. Input bindings carry both the
;;; source revision and digest so a green exit cannot float across snapshots.
(def AssuranceVerifierInput
  (assurance-record-type 'aitia/verifier-input
    direct-slots:
    (list (text-slot 'identity) (text-slot 'revision)
          (enum-slot 'digest assurance-digest?))))
(def (verifier-input-list? input-values) => :boolean
  (if (and (list? input-values) (every assurance-verifier-input? input-values)) #t #f))
(def AssuranceVerifierOutcome
  (assurance-record-type 'aitia/verifier-outcome
    direct-slots:
    (list (text-slot 'identity)
          (enum-slot 'status
                     (one-of '(succeeded failed timed-out unavailable indeterminate)))
          (text-slot 'producer) (text-slot 'tool) (text-slot 'tool-version)
          (text-slot 'obligation) (text-slot 'subject) (text-slot 'scope)
          (text-slot 'snapshot-revision)
          (enum-slot 'snapshot-context-digest assurance-digest?)
          (enum-slot 'inputs verifier-input-list?)
          (enum-slot 'output-digest maybe-digest?)
          (enum-slot 'accountable-authority maybe-text?)
          (enum-slot 'review-scope maybe-text?))))
(def AssuranceEvidenceAdmissionReceipt
  (assurance-record-type 'aitia/evidence-admission-receipt
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.evidence-admission")))
          (text-slot 'outcome) (text-slot 'obligation)
          (enum-slot 'outcome-digest assurance-digest?)
          (enum-slot 'snapshot-digest assurance-digest?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'eligible? boolean?)
          (enum-slot 'blocker
                     (lambda (value)
                       (or (not value)
                           (memq value
                                 '(outcome-not-successful snapshot-conflicted
                                   stale-obligation
                                   outcome-binding-mismatch missing-output
                                   missing-inputs duplicate-inputs
                                   input-binding-mismatch
                                   human-authority-missing)))))
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; Exact subject for a Host-owned Agentic AI Lab verification adapter.  No
;;; caller-authored presentation slot is an execution attestation by itself.
(def AssuranceVerificationSubject
  (assurance-record-type 'aitia/verification-subject
    direct-slots:
    (list (enum-slot 'snapshot (lambda (value) (assurance-snapshot? value)))
          (enum-slot 'obligation (lambda (value) (assurance-obligation? value)))
          (enum-slot 'evidence (lambda (value) (assurance-evidence? value)))
          (enum-slot 'outcome
                     (lambda (value) (assurance-verifier-outcome? value))))))

;;; Host-checked support inventory is an input to Decision evaluation, not a
;;; Decision or an authority receipt. A POO presentation cannot grant release.
(def (required-support-blocker? value) => :boolean
  (if (or (not value)
          (memq value '(obligation-missing obligation-stale support-link-missing
                        admission-missing admission-invalid
                        evidence-link-missing counterevidence-present claim-not-current source-changed)))
    #t #f))
(def AssessmentRequiredSupport
  (assurance-record-type 'aitia/required-support-assessment
    direct-slots:
    (list (text-slot 'obligation)
          (enum-slot 'supported? boolean?)
          (enum-slot 'blocker required-support-blocker?))))
(def (required-support-list? input-values) => :boolean
  (if (and (list? input-values) (every assessment-required-support? input-values)) #t #f))
(def (required-support-global-blocker? value) => :boolean
  (if (memq value '(snapshot-conflicted snapshot-unresolved claim-not-current
                    no-requirements duplicate-requirements
                    assumptions-unresolved defeaters-unresolved
                    claim-state-blocked challenge-unresolved source-changed))
    #t #f))
(def (required-support-global-blockers? input-values) => :boolean
  (if (and (list? input-values)
           (every required-support-global-blocker? input-values))
    #t #f))
;;; An inert witness records the exact verification and the declared method.
;;; It does not establish a stronger proposition or confer authority.
(def AssuranceSupportWitness
  (assurance-record-type 'aitia/support-witness
    direct-slots:
    (list (text-slot 'obligation) (text-slot 'evidence)
          (text-slot 'admission) (text-slot 'relation)
          (text-slot 'outcome)
          (enum-slot 'outcome-digest assurance-digest?)
          (text-slot 'scope)
          (enum-slot 'declared-evidence-kind assurance-evidence-kind?)
          (enum-slot 'capability symbol?)
          (text-slot 'producer) (text-slot 'tool) (text-slot 'tool-version)
          (enum-slot 'input-artifacts text-list?)
          (enum-slot 'expires-at nonnegative-integer?))))
(def (support-witness-list? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (value) (assurance-record? AssuranceSupportWitness value))
                  input-values))
    #t #f))
(def AssuranceAssumptionAssessment
  (assurance-record-type 'aitia/assumption-assessment
    direct-slots:
    (list (text-slot 'assumption)
          (enum-slot 'owner maybe-text?)
          (enum-slot 'review-policy maybe-text?)
          (enum-slot 'obligation maybe-text?)
          (enum-slot 'admission maybe-text?)
          (enum-slot 'blocker
                     (one-of '(#f assumption-missing scope-mismatch assumption-unavailable
                               review-policy-unhandled validity-unqualified review-missing
                               claim-not-current source-changed))))))
(def (assumption-assessments? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (value) (assurance-record? AssuranceAssumptionAssessment value))
                  input-values))
    #t #f))
(def AssuranceChallengeAssessment
  (assurance-record-type 'aitia/challenge-assessment
    direct-slots:
    (list (text-slot 'challenge) (text-slot 'revision)
          (enum-slot 'kind (one-of '(counterexample finding)))
          (enum-slot 'state assurance-state?)
          (text-slot 'subject) (text-slot 'evidence)
          (enum-slot 'evidence-digest maybe-digest?)
          (enum-slot 'scope maybe-text?) (enum-slot 'obligation maybe-text?)
          (enum-slot 'relation maybe-text?))))
(def (challenge-assessments? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (value) (assurance-record? AssuranceChallengeAssessment value))
                  input-values))
    #t #f))
(def AssuranceResidualDisposition
  (assurance-record-type 'aitia/residual-disposition
    direct-slots:
    (list (text-slot 'obligation) (text-slot 'decision) (text-slot 'authority)
          (text-slot 'policy) (text-slot 'policy-revision) (text-slot 'admission)
          (enum-slot 'outcome-digest assurance-digest?))))
(def (residual-dispositions? input-values) => :boolean
  (if (and (list? input-values)
           (every (lambda (value) (assurance-record? AssuranceResidualDisposition value))
                  input-values))
    #t #f))
(def AssuranceRequiredSupport
  (assurance-record-type 'aitia/required-support
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.required-support")))
          (text-slot 'claim) (text-slot 'claim-revision)
          (text-slot 'subject) (text-slot 'predicate) (text-slot 'scope)
          (enum-slot 'assumptions text-list?)
          (enum-slot 'assumption-assessments assumption-assessments?)
          (enum-slot 'challenges challenge-assessments?)
          (enum-slot 'residual-dispositions residual-dispositions?)
          (enum-slot 'defeaters text-list?)
          (enum-slot 'snapshot-digest assurance-digest?)
          (enum-slot 'semantic-snapshot-digest assurance-digest?)
          (enum-slot 'requirements required-support-list?)
          (enum-slot 'witnesses support-witness-list?)
          (enum-slot 'blockers required-support-global-blockers?)
          (enum-slot 'complete? boolean?)
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; A Host-issued preflight proves only that an undecided Decision and its
;;; required support were current at issuance. Governance owns authority.
(def AssuranceDecisionPreflight
  (assurance-record-type 'aitia/decision-preflight
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.decision-preflight")))
          (text-slot 'identity)
          (text-slot 'issuer)
          (text-slot 'decision)
          (text-slot 'claim)
          (enum-slot 'snapshot-digest assurance-digest?)
          (enum-slot 'release-authorized? (one-of '(#f))))))

;;; A composition needs its own snapshot-bound obligation. Component support
;;; remains separate and cannot discharge this structural requirement.
(def AssuranceCompositionRequirement
  (assurance-record-type 'aitia/composition-requirement
    direct-slots:
    (list (text-slot 'composition-claim)
          (enum-slot 'component-claims text-list?)
          (enum-slot 'direct-obligations text-list?)
          (enum-slot 'current-obligations text-list?)
          (enum-slot 'blocker composition-blocker?))))
(def (composition-requirement-list? input-values) => :boolean
  (if (and (list? input-values)
           (every assurance-composition-requirement? input-values))
    #t #f))
(def AssuranceCompositionDerivation
  (assurance-record-type 'aitia/composition-derivation
    direct-slots:
    (list (enum-slot 'schema
                     (lambda (value)
                       (equal? value "lambda-aitia.composition-requirements")))
          (text-slot 'identity)
          (enum-slot 'snapshot-digest assurance-digest?)
          (enum-slot 'requirements composition-requirement-list?)
          (enum-slot 'digest assurance-digest?)
          (enum-slot 'verifier-executed? (one-of '(#f)))
          (enum-slot 'release-authorized? (one-of '(#f))))))

(defstruct assurance-invalidation-receipt-record
  (identity snapshot-digest changed impacted invalidated-evidence
   required-obligations invalidated-decisions blocked-effects witnesses unresolved
   strong-components cyclic-components
   temporal-proven? release-authorized? runtime-executed?)
  transparent: #t
  final: #t)

(def (node-of-kind? (class :~ object?) (kind : :symbol) value) => :boolean
  (if (and (assurance-record? class value) (eq? (.ref value 'kind) kind)) #t #f))
(def (assurance-node? value) => :boolean
  (if (and (object? value) (.slot? value 'kind)
           (case (.ref value 'kind)
             ((artifact) (assurance-record? AssuranceArtifact value))
             ((claim) (assurance-record? AssuranceClaim value))
             ((assumption) (assurance-record? AssuranceAssumption value))
             ((observation) (assurance-record? AssuranceObservation value))
             ((event) (assurance-record? AssuranceEvent value))
             ((action) (assurance-record? AssuranceAction value))
             ((obligation) (assurance-record? AssuranceObligation value))
             ((evidence) (assurance-record? AssuranceEvidence value))
             ((counterexample) (assurance-record? AssuranceCounterexample value))
             ((finding) (assurance-record? AssuranceFinding value))
             ((decision) (assurance-record? AssuranceDecision value))
             ((effect) (assurance-record? AssuranceEffect value))
             (else #f)))
    #t #f))
(def (assurance-artifact? value) => :boolean
  (node-of-kind? AssuranceArtifact 'artifact value))
(def (assurance-claim? value) => :boolean
  (node-of-kind? AssuranceClaim 'claim value))
(def (assurance-assumption? value) => :boolean
  (node-of-kind? AssuranceAssumption 'assumption value))
(def (assurance-observation? value) => :boolean
  (node-of-kind? AssuranceObservation 'observation value))
(def (assurance-event? value) => :boolean
  (node-of-kind? AssuranceEvent 'event value))
(def (assurance-action? value) => :boolean
  (node-of-kind? AssuranceAction 'action value))
(def (assurance-obligation? value) => :boolean
  (node-of-kind? AssuranceObligation 'obligation value))
(def (assurance-evidence? value) => :boolean
  (node-of-kind? AssuranceEvidence 'evidence value))
(def (assurance-counterexample? value) => :boolean
  (node-of-kind? AssuranceCounterexample 'counterexample value))
(def (assurance-finding? value) => :boolean
  (node-of-kind? AssuranceFinding 'finding value))
(def (assurance-decision? value) => :boolean
  (node-of-kind? AssuranceDecision 'decision value))
(def (assurance-effect? value) => :boolean
  (node-of-kind? AssuranceEffect 'effect value))
(def (assurance-relation? value) => :boolean
  (if (and (assurance-record? AssuranceRelation value)
           (eq? (.ref value 'plane)
                (assurance-relation-kind-plane (.ref value 'relation))))
    #t #f))
(def (assurance-snapshot? value) => :boolean
  (assurance-record? AssuranceSnapshot value))
(def (assurance-replacement-requirement? value) => :boolean
  (assurance-record? AssuranceReplacementRequirement value))
(def (assurance-replacement-derivation? value) => :boolean
  (assurance-record? AssuranceReplacementDerivation value))
(def (assurance-replacement-declaration-receipt? value) => :boolean
  (if (and (assurance-record? AssuranceReplacementDeclarationReceipt value)
           (eq? (not (.ref value 'blocker))
                (if (.ref value 'final-snapshot-digest) #t #f)))
    #t #f))
(def (assurance-verification-policy? value) => :boolean
  (assurance-record? AssuranceVerificationPolicy value))
(def (assurance-verification-request? value) => :boolean
  (if (and (assurance-record? AssuranceVerificationRequest value)
           (eq? (.ref value 'selected?)
                (not (.ref value 'blocker))))
    #t #f))
(def (assurance-verification-plan? value) => :boolean
  (if (and (assurance-record? AssuranceVerificationPlan value)
           (equal?
            (.ref value 'selected-obligations)
            (map (lambda (request) (.ref request 'obligation-identity))
                 (filter (lambda (request) (.ref request 'selected?))
                         (.ref value 'requests))))
           (equal?
            (.ref value 'blocked-obligations)
            (map (lambda (request) (.ref request 'obligation-identity))
                 (filter (lambda (request) (not (.ref request 'selected?)))
                         (.ref value 'requests)))))
    #t #f))
(def (assurance-verifier-candidate? value) => :boolean
  (assurance-record? AssuranceVerifierCandidate value))
(def (assurance-verifier-choice? value) => :boolean
  (if (and (assurance-record? AssuranceVerifierChoice value)
           (eq? (.ref value 'selected?)
                (eq? (.ref value 'reason) 'chosen)))
    #t #f))
(def (assurance-verifier-choice-receipt? value) => :boolean
  (assurance-record? AssuranceVerifierChoiceReceipt value))
(def (assurance-verifier-input? value) => :boolean
  (assurance-record? AssuranceVerifierInput value))
(def (assurance-verifier-outcome? value) => :boolean
  (assurance-record? AssuranceVerifierOutcome value))
(def (assurance-evidence-admission-receipt? value) => :boolean
  (if (and (assurance-record? AssuranceEvidenceAdmissionReceipt value)
           (eq? (.ref value 'eligible?) (not (.ref value 'blocker))))
    #t #f))
(def (assessment-required-support? value) => :boolean
  (if (and (assurance-record? AssessmentRequiredSupport value)
           (eq? (.ref value 'supported?) (not (.ref value 'blocker))))
    #t #f))
(def (assurance-required-support? value) => :boolean
  (if (and (assurance-record? AssuranceRequiredSupport value)
           (eq? (.ref value 'complete?)
                (and (null? (.ref value 'blockers))
                     (pair? (.ref value 'requirements))
                     (every (lambda (item) (.ref item 'supported?))
                            (.ref value 'requirements)))))
    #t #f))
(def (assurance-decision-preflight? value) => :boolean
  (assurance-record? AssuranceDecisionPreflight value))
(def (assurance-verification-subject? value) => :boolean
  (assurance-record? AssuranceVerificationSubject value))
(def (assurance-composition-requirement? value) => :boolean
  (assurance-record? AssuranceCompositionRequirement value))
(def (assurance-composition-derivation? value) => :boolean
  (assurance-record? AssuranceCompositionDerivation value))
(def (assurance-invalidation-receipt? value) => :boolean
  (if (assurance-invalidation-receipt-record? value) #t #f))
(def (assurance-invalidation-receipt-ref receipt (name : :symbol))
  (unless (assurance-invalidation-receipt? receipt)
    (error "not an assurance invalidation receipt" receipt))
  (using (receipt :- assurance-invalidation-receipt-record)
    (case name
      ((identity) receipt.identity)
      ((snapshot-digest) receipt.snapshot-digest)
      ((changed) receipt.changed)
      ((impacted) receipt.impacted)
      ((invalidated-evidence) receipt.invalidated-evidence)
      ((required-obligations) receipt.required-obligations)
      ((invalidated-decisions) receipt.invalidated-decisions)
      ((blocked-effects) receipt.blocked-effects)
      ((witnesses) receipt.witnesses)
      ((unresolved) receipt.unresolved)
      ((strong-components) receipt.strong-components)
      ((cyclic-components) receipt.cyclic-components)
      ((temporal-proven?) receipt.temporal-proven?)
      ((release-authorized?) receipt.release-authorized?)
      ((runtime-executed?) receipt.runtime-executed?)
      (else (error "unknown assurance invalidation receipt field" name)))))
