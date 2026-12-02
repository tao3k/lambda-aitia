;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Boundary: compiled sibling module bridging Lambda Aitia's native
;;; gerbil-ascent GitOps semantics directly onto Agentic AI Lab's
;;; `modules/graph-engine` (`obligation-graph`, `ascent-reconciler`,
;;; `dag-frontier-scheduler`) and `modules/funflow` (`durable-dag`, `cas-store`,
;;; `governed-runner`, leaf `control-plane/*`).
;;;
;;; Strictly typed: ZERO `Any` / `Fun Any <- Any`. Every FunFlow capability
;;; declares concrete POO input/output Record contracts validated on every edge.

(import (only-in :clan/poo/object .o .get .ref .slot? object?)
        (only-in :clan/poo/type Fun validate)
        (only-in :std/list/list every filter filter-map find)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/control-plane/task
                 make-pure-task)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/control-plane/flow
                 flow? task-flow flow-arr flow-then flow-fanout flow-input-contract)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/control-plane/runner
                 make-runner)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/control-plane/strategy
                 make-local-eager-strategy)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/control-plane/runtime-adapter
                 make-request-only-adapter)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/cas-store
                 make-funflow-cas-store)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/durable-dag
                 ParallelFrontierStrategy.)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/governed-runner
                 make-governed-funflow-runner governed-funflow-run)
        (only-in :tao3k/agentic-ai-lab/modules/graph-engine/obligation-graph
                 make-obligation make-hypothesis make-evidence-fact
                 make-deterministic-task-node deterministic-task-node?
                 make-synthesis-hole make-obligation-graph obligation-graph?
                 obligation-graph-premise-digest
                 obligation-graph-with-evidence obligation-graph-with-tasks
                 obligation-graph-live-evidence
                 obligation-graph-mark-task-completed
                 obligation-graph-mark-hole-attempted
                 obligation-graph-record-branch-matrix
                 obligation-graph-add-human-inbox
                 obligation-graph-apply-event)
        (only-in :tao3k/agentic-ai-lab/modules/graph-engine/ascent-reconciler
                 ascent-reconcile-frontier)
        (only-in :tao3k/agentic-ai-lab/modules/graph-engine/dag-frontier-scheduler
                 plan-funflow-c4-frontier)
        (only-in "../gitops/commit-semantics.ss" gitops-commit-semantics)
        (only-in "../gitops/commit-evidence.ss" gitops-commit-evidence)
        (only-in "./choice.ss"
                 workflow-solve-gitops-choices
                 workflow-solve-sdlc-choices
                 workflow-choice-hypotheses
                 workflow-choice-arrow-entry
                 workflow-choice-flow-plan
                 workflow-execute-choice-worlds
                 workflow-converge-choice-worlds
                 workflow-open-obligation-session
                 workflow-session-snapshot
                 workflow-session-append-evidence!
                 workflow-session-retract-evidence!)
        (only-in "./types.ss"
                 WorkflowEffectClass WorkflowOriginTier WorkflowTypeDescriptor
                 GitOpsCutRequest GitOpsCutEvidence
                 GitOpsConfigRequest GitOpsConfigEvidence
                 GitOpsSemanticsRequest GitOpsSemanticsEvidence
                 GitOpsApplyRequest GitOpsApplyEvidence
                 SdlcLifecycleRequest SdlcLifecycleEvidence))

(export workflow-make-pure-runner
        workflow-flow-arr
        workflow-flow-then
        workflow-flow-fanout
        workflow-arrow-task-node
        workflow-choice-arrow-entry
        workflow-pure-task-node
        workflow-evidence-fact
        workflow-with-evidence
        workflow-live-evidence
        workflow-dag-patch
        workflow-competing-branches
        workflow-raw-tool-call
        workflow-solve-gitops-choices
        workflow-solve-sdlc-choices
        workflow-choice-flow-plan
        workflow-execute-choice-worlds
        workflow-converge-choice-worlds
        workflow-open-obligation-session
        workflow-session-snapshot
        workflow-session-append-evidence!
        workflow-session-retract-evidence!
        workflow-gitops-commit-graph
        workflow-sdlc-lifecycle-graph
        workflow-reconcile-frontier
        workflow-admit-proposal
        workflow-reconcile-step
        workflow-reconcile
        workflow-reconcile-events
        workflow-retract-premise)

(def +cut-observe-sig+ (Fun GitOpsCutEvidence <- GitOpsCutRequest))
(def +config-audit-sig+ (Fun GitOpsConfigEvidence <- GitOpsConfigRequest))
(def +semantics-assess-sig+ (Fun GitOpsSemanticsEvidence <- GitOpsSemanticsRequest))
(def +apply-commit-sig+ (Fun GitOpsApplyEvidence <- GitOpsApplyRequest))
(def +sdlc-lifecycle-sig+ (Fun SdlcLifecycleEvidence <- SdlcLifecycleRequest))

(def (opt-ref obj (key : :symbol) default)
  (if (and (object? obj) (.slot? obj key))
    (.ref obj key)
    default))

(def (workflow-make-pure-runner
      env-digest: (env-digest : :string := "sha256:lambda-aitia-workflow-v1")
      source-cut: (source-cut : :string := "cut-1"))
  (make-governed-funflow-runner
   (make-runner (make-local-eager-strategy) (make-request-only-adapter))
   cas-store: (make-funflow-cas-store)
   env-digest: env-digest
   source-cut: source-cut))

(def (make-typed-capability-flow (name : :symbol) (signature :~ object?) (proc : :procedure))
  (task-flow name (make-pure-task name signature proc)))

;;; Native FunFlow Arrow combinators with strict POO Type descriptors (zero `Any`).
(def (workflow-flow-arr (name : :symbol) input-type output-type (proc : :procedure))
  (validate WorkflowTypeDescriptor input-type)
  (validate WorkflowTypeDescriptor output-type)
  (flow-arr name (Fun output-type <- input-type) proc))

(def (workflow-flow-then (name : :symbol) (left :~ flow?) (right :~ flow?))
  (flow-then name left right))

(def (workflow-flow-fanout (name : :symbol) (left :~ flow?) (right :~ flow?))
  (flow-fanout name left right))

;;; Wrap ANY native FunFlow `flow?` Arrow (sequential `flow-then`, parallel
;;; `flow-fanout`, `flow-arr`, `flow-map`) directly as a DeterministicTaskNode.
(def (workflow-arrow-task-node
      (task-id : :string) (obligation-id : :string) (produces-evidence-id : :string)
      arrow input
      required-evidence-ids: (required-evidence-ids :~ list? := '())
      premise-ids: (premise-ids :~ list? := '())
      read-footprint: (read-footprint :~ list? := '())
      write-footprint: (write-footprint :~ list? := '())
      effect-class: (effect-class 'pure-cas))
  (unless (flow? arrow)
    (error "workflow-arrow-task-node expects a native FunFlow flow? Arrow" arrow))
  (validate WorkflowEffectClass effect-class)
  (validate (flow-input-contract arrow) input)
  (make-deterministic-task-node
   task-id obligation-id produces-evidence-id
   arrow
   input
   required-evidence-ids: required-evidence-ids
   premise-ids: premise-ids
   read-footprint: read-footprint
   write-footprint: write-footprint
   effect-class: effect-class))

;;; Construct a strongly typed FunFlow deterministic task node.
;;; Both `input-type` and `output-type` must be explicit POO Type descriptors,
;;; and `input` is validated against `input-type` before entering the DAG.
(def (workflow-pure-task-node
      (task-id : :string) (obligation-id : :string) (produces-evidence-id : :string)
      (flow-name : :symbol) input-type output-type (proc : :procedure) input
      required-evidence-ids: (required-evidence-ids :~ list? := '())
      premise-ids: (premise-ids :~ list? := '())
      read-footprint: (read-footprint :~ list? := '())
      write-footprint: (write-footprint :~ list? := '())
      effect-class: (effect-class 'pure-cas))
  (validate WorkflowTypeDescriptor input-type)
  (validate WorkflowTypeDescriptor output-type)
  (validate WorkflowEffectClass effect-class)
  (validate input-type input)
  (let ((sig (Fun output-type <- input-type)))
    (make-deterministic-task-node
     task-id obligation-id produces-evidence-id
     (make-typed-capability-flow flow-name sig proc)
     input
     required-evidence-ids: required-evidence-ids
     premise-ids: premise-ids
     read-footprint: read-footprint
     write-footprint: write-footprint
     effect-class: effect-class)))

(def (workflow-origin-tier->trust-role (tier : :symbol)) => :symbol
  (case tier
    ((human-decision) 'user-intent)
    ((derived-claim) 'model-proposal)
    (else tier)))

(def (workflow-evidence-fact
      (evidence-id : :string) (payload :~ object?)
      cut: (cut : :fixnum := 1)
      premise-ids: (premise-ids :~ list? := '())
      origin-tier: (origin-tier 'observed-fact))
  (validate WorkflowOriginTier origin-tier)
  (make-evidence-fact
   evidence-id payload cut: cut premise-ids: premise-ids
   origin-tier: (workflow-origin-tier->trust-role origin-tier)))

(def (workflow-with-evidence (graph :~ obligation-graph?) (fact :~ object?))
  (obligation-graph-with-evidence graph fact))

(def (workflow-live-evidence (graph :~ obligation-graph?))
  (obligation-graph-live-evidence graph))

(def (workflow-dag-patch (tasks :~ list?))
  (.o (kind := 'typed-funflow-dag-patch)
      (tasks := tasks)))

(def (workflow-competing-branches (branches :~ list?))
  (.o (kind := 'bounded-competing-branches)
      (branches := branches)))

(def (workflow-raw-tool-call (tool-name : :symbol) (args :~ list?))
  (.o (kind := 'raw-single-step-tool-call)
      (tool-name := tool-name)
      (args := args)))

(def (observation-for-obligation (observations :~ list?) (obligation-id : :string))
  (find (lambda (obs)
          (and (object? obs)
               (.slot? obs 'obligation)
               (equal? (.get obs obligation) obligation-id)
               (eq? (.get obs outcome) 'passed)))
        observations))

(def (resolve-gitops-check-specs (profile : :string) required-checks)
  (cond
   ((and (list? required-checks) (pair? required-checks))
    required-checks)
   ((equal? profile "nasa/sdlc/npr-7150.2")
    '(("SWE-083" "jj.recorded-change")
      ("SWE-084" "jj.configuration-audit")))
   (else
    '(("sdlc.change-record" "jj.recorded-change")
      ("sdlc.config-audit" "jj.configuration-audit")))))

(def (check-evidence-id (req-id : :string))
  (string-append "ev:" req-id))

(def (check-spec-title (req-id : :string) (method : :string))
  (cond
   ((equal? method "jj.recorded-change")
    (string-append "Record complete working-copy change inventory at current cut (" req-id ")"))
   ((equal? method "jj.configuration-audit")
    (string-append "Audit recorded project and VCS configuration at current cut (" req-id ")"))
   (else
    (string-append "Observe deterministic verification check " method " for " req-id))))

(def (make-check-evidence-fact
      (req-id : :string) (method : :string) (commit-id : :string)
      (paths :~ list?) (cut-index : :fixnum) (cut-premise : :string))
  (let ((payload
         (if (equal? method "jj.recorded-change")
           (.o (kind := 'observed-cut) (commit := commit-id) (paths := paths))
           (.o (kind := 'audited-config) (commit := commit-id)))))
    (make-evidence-fact
     (check-evidence-id req-id)
     payload
     cut: cut-index
     premise-ids: (list cut-premise)
     origin-tier: 'observed-fact)))

(def (make-check-task-node
      (req-id : :string) (method : :string) (commit-id : :string)
      (paths :~ list?) (cut-premise : :string))
  (if (equal? method "jj.recorded-change")
    (make-deterministic-task-node
     (string-append "task:" method ":" req-id)
     req-id
     (check-evidence-id req-id)
     (make-typed-capability-flow 'jj-observe-cut +cut-observe-sig+
       (lambda (req)
         (.o (kind := 'observed-cut)
             (commit := (.get req commit))
             (paths := (.get req paths)))))
     (.o (commit := commit-id) (paths := paths))
     premise-ids: (list cut-premise)
     read-footprint: '(workspace-tree)
     write-footprint: '()
     effect-class: 'verified-epistemic)
    (make-deterministic-task-node
     (string-append "task:" method ":" req-id)
     req-id
     (check-evidence-id req-id)
     (make-typed-capability-flow 'jj-config-audit +config-audit-sig+
       (lambda (req)
         (.o (kind := 'audited-config)
             (commit := (.get req commit)))))
     (.o (commit := commit-id))
     premise-ids: (list cut-premise)
     read-footprint: '(jj-configuration)
     write-footprint: '()
     effect-class: 'verified-epistemic)))

;;; Build an immutable Lab `ObligationGraph.` directly from Lambda Aitia's
;;; two-stage native `gerbil-ascent` pipeline, dynamically parameterized by the
;;; selected SDLC Core or Standard Profile (`profile` + `required-checks`):
;;;   Stage 1: stratified `gitops-commit-semantics` + `gitops-commit-evidence`
;;;   Stage 2: Lean-verified `relational-choice-program` (`workflow-solve-gitops-choices`)
(def (workflow-gitops-commit-graph
      (naming :~ object?) (cut :~ object?) (sources :~ list?)
      (paths :~ list?) (proposals :~ list?)
      graph-id: (graph-id : :string := "aitia.gitops-commit")
      profile: (profile : :string := "lambda-aitia/sdlc")
      required-checks: (required-checks #f)
      cut-index: (cut-index : :fixnum := 1)
      observations: (observations :~ list? := '())
      approval-live?: (approval-live? : :boolean := #f)
      cedar-grant-live?: (cedar-grant-live? : :boolean := #t)
      candidate-offers: (candidate-offers :~ list? := '())
      forbidden-scopes: (forbidden-scopes :~ list? := '())
      state-budget: (state-budget : :fixnum := 32)
      extra-hypotheses: (extra-hypotheses :~ list? := '())
      extra-evidence: (extra-evidence :~ list? := '())
      extra-tasks: (extra-tasks :~ list? := '()))
  (let* ((commit-id (.get cut commit))
         (cut-premise (string-append "premise:cut:" commit-id))
         (check-specs (resolve-gitops-check-specs profile required-checks))
         (check-ids (map car check-specs))
         (check-ev-ids (map check-evidence-id check-ids))
         (semantics (gitops-commit-semantics naming cut sources paths proposals))
         (choice-solution (workflow-solve-gitops-choices
                           semantics cut
                           approval-live?: approval-live?
                           candidate-offers: candidate-offers
                           forbidden-scopes: forbidden-scopes
                           state-budget: state-budget))
         (evidence-view (gitops-commit-evidence cut check-ids observations))
         (eligible-rows (.get semantics eligible))
         (eligible? (and (pair? eligible-rows)
                         (null? (.get semantics open))
                         (null? (.get semantics unscoped-paths))))
         (live-check-evidence
          (filter-map
           (lambda (spec)
             (let ((req-id (car spec))
                   (method (cadr spec)))
               (and (observation-for-obligation observations req-id)
                    (make-check-evidence-fact req-id method commit-id paths cut-index cut-premise))))
           check-specs))
         (live-evidence
          (append
           live-check-evidence
           (if approval-live?
             (list (make-evidence-fact
                    "ev:gitops-human-approval"
                    (.o (kind := 'signed-commit-approval) (commit := commit-id))
                    cut: cut-index
                    premise-ids: (list cut-premise)
                    origin-tier: 'user-intent))
             '())
           extra-evidence))
         (check-obligations
          (map (lambda (spec)
                 (let ((req-id (car spec))
                       (method (cadr spec)))
                   (make-obligation
                    req-id
                    title: (check-spec-title req-id method)
                    required-evidence-ids: (list (check-evidence-id req-id))
                    premise-ids: (list cut-premise))))
               check-specs))
         (obligations
          (append
           check-obligations
           (list
            (make-obligation
             "gitops.commit-semantics"
             title: "Ground commit title, scope, reference, and language via native ASCENT"
             required-evidence-ids: '("ev:gitops-commit-semantics")
             depends-on: check-ids
             premise-ids: (list cut-premise))
            (make-obligation
             "gitops.commit-review-approved"
             title: "Human audit decision bound to current cut and rendered preview"
             required-evidence-ids: '("ev:gitops-human-approval")
             depends-on: '("gitops.commit-semantics")
             active-defeaters: (if approval-live? '() '(missing-signed-commit-approval))
             premise-ids: (list cut-premise))
            (make-obligation
             "gitops.commit-applied"
             title: "Apply reviewed commit through fenced durable admission"
             required-evidence-ids: '("ev:gitops-commit-receipt")
             depends-on: '("gitops.commit-review-approved")
             active-defeaters: (if approval-live? '() '(fenced-effect-requires-human-approval))
             premise-ids: (list cut-premise)))))
         (check-tasks
          (map (lambda (spec)
                 (make-check-task-node (car spec) (cadr spec) commit-id paths cut-premise))
               check-specs))
         (det-tasks
          (append
           check-tasks
           (if eligible?
             (list
              (make-deterministic-task-node
               "task:gitops-assess-semantics"
               "gitops.commit-semantics"
               "ev:gitops-commit-semantics"
               (make-typed-capability-flow 'gitops-assess-semantics +semantics-assess-sig+
                 (lambda (req)
                   (.o (kind := 'semantics-eligible)
                       (commit := (.get req commit))
                       (eligible := (.get req eligible)))))
               (.o (commit := commit-id) (eligible := eligible-rows))
               required-evidence-ids: check-ev-ids
               premise-ids: (list cut-premise)
               read-footprint: '(commit-semantics)
               write-footprint: '()
               effect-class: 'pure-cas))
             '())
           (if approval-live?
             (list
              (make-deterministic-task-node
               "task:gitops-apply-commit"
               "gitops.commit-applied"
               "ev:gitops-commit-receipt"
               (make-typed-capability-flow 'gitops-apply-commit +apply-commit-sig+
                 (lambda (req)
                   (.o (kind := 'commit-applied-receipt)
                       (commit := (.get req commit)))))
               (.o (commit := commit-id))
               required-evidence-ids: '("ev:gitops-human-approval" "ev:gitops-commit-semantics")
               premise-ids: (list cut-premise)
               read-footprint: '(commit-semantics approval-journal)
               write-footprint: '(jj-commit-history)
               effect-class: 'fenced-effect
               idempotency-key: (string-append "idem:gitops-apply:" commit-id)))
             '())
           extra-tasks))
         (synthesis-holes
          (list
           (make-synthesis-hole
            "hole:gitops-commit-narration-or-scope"
            "gitops.commit-semantics"
            description: "Propose a bounded TypedFunflowDagPatch or BoundedCompetingBranches to resolve unscoped paths or incomplete commit narration."
            premise-ids: (list cut-premise)
            max-branches: 4)))
         (hypotheses (append (workflow-choice-hypotheses choice-solution) extra-hypotheses)))
    (.o (:: @ (make-obligation-graph
               graph-id
               cut: cut-index
               obligations: obligations
               hypotheses: hypotheses
               evidence: live-evidence
               det-tasks: det-tasks
               synthesis-holes: synthesis-holes
               cedar-grant-live?: cedar-grant-live?))
        (profile := profile)
        (check-obligation-ids := check-ids)
        (semantics-assessment := semantics)
        (choice-solution := choice-solution)
        (evidence-assessment := evidence-view)
        (cut-premise := cut-premise))))

(def (default-sdlc-profile-extra-obligations (profile : :string))
  (cond
   ((equal? profile "lambda-aitia/sdlc/open-security")
    '("sec.sbom-provenance" "sec.dependency-audit" "sec.threat-model-review"))
   ((equal? profile "nasa/sdlc/npr-7150.2")
    '("SWE-052" "SWE-065" "SWE-084"))
   (else '())))

;;; Pure functional ObligationGraph builder for multi-profile SDLC lifecycle workflows
;;; (`lambda-aitia/sdlc`, `lambda-aitia/sdlc/open-security`, `nasa/sdlc/npr-7150.2`).
;;; Combines Stage-2 `workflow-solve-sdlc-choices` competing design worlds with
;;; profile-parameterized FunFlow CAS tasks and an explicit human release gate.
(def (workflow-sdlc-lifecycle-graph
      (change-id : :string) (design-alternatives :~ list?)
      graph-id: (graph-id : :string := "graph:sdlc-lifecycle")
      profile: (profile : :string := "lambda-aitia/sdlc")
      extra-obligations: (extra-obligations :~ list? := '())
      observed-obligations: (observed-obligations :~ list? := '())
      requirements-traced?: (requirements-traced? : :boolean := #t)
      verified?: (verified? : :boolean := #f)
      retirement-clear?: (retirement-clear? : :boolean := #t)
      approval-live?: (approval-live? : :boolean := #f)
      release-published?: (release-published? : :boolean := #f)
      refuted-designs: (refuted-designs :~ list? := '())
      required-design: (required-design #f)
      cut-index: (cut-index : :fixnum := 1)
      state-budget: (state-budget : :fixnum := 32)
      extra-evidence: (extra-evidence :~ list? := '()))
  (let* ((cut-premise (string-append "premise:sdlc:" change-id))
         (choice-solution
          (workflow-solve-sdlc-choices
           change-id design-alternatives
           verified?: verified?
           retirement-clear?: retirement-clear?
           approval-live?: approval-live?
           refuted-designs: refuted-designs
           required-design: required-design
           state-budget: state-budget))
         (unique-design? (= (.get choice-solution world-count) 1))
         (profile-extras
          (if (pair? extra-obligations)
            extra-obligations
            (default-sdlc-profile-extra-obligations profile)))
         (extra-ev-ids
          (map (lambda (ob) (string-append "ev:sdlc:" ob)) profile-extras))
         (extra-ob-specs
          (map (lambda (ob ev-id)
                 (make-obligation ob
                                  title: (string-append "Profile (" profile ") obligation " ob)
                                  required-evidence-ids: (list ev-id)
                                  premise-ids: (list cut-premise)))
               profile-extras extra-ev-ids))
         (obligations
          (append
           (list
            (make-obligation "sdlc.requirements-traced"
                             title: "Trace change requirements to engineering design elements"
                             required-evidence-ids: '("ev:sdlc-requirements-traced")
                             premise-ids: (list cut-premise))
            (make-obligation "sdlc.design-alternatives-assessed"
                             title: "Assess competing design alternatives without premature collapse"
                             required-evidence-ids: '("ev:sdlc-design-assessed")
                             active-defeaters: (if unique-design? '() '(competing-design-alternatives))
                             premise-ids: (list cut-premise))
            (make-obligation "sdlc.verification-observed"
                             title: "Observe verification evidence bound to current cut"
                             required-evidence-ids: '("ev:sdlc-verification-observed")
                             premise-ids: (list cut-premise))
            (make-obligation "sdlc.retirement-impact-audited"
                             title: "Audit retirement and causal trajectory impact"
                             required-evidence-ids: '("ev:sdlc-retirement-audited")
                             premise-ids: (list cut-premise)))
           extra-ob-specs
           (list
            (make-obligation "sdlc.release-approved"
                             title: "Explicit human governance approval bound to current SDLC cut"
                             required-evidence-ids: '("ev:sdlc-human-approval")
                             depends-on: (append '("sdlc.requirements-traced"
                                                   "sdlc.design-alternatives-assessed"
                                                   "sdlc.verification-observed"
                                                   "sdlc.retirement-impact-audited")
                                                 profile-extras)
                             active-defeaters: (if approval-live? '() '(missing-human-release-approval))
                             premise-ids: (list cut-premise))
            (make-obligation "sdlc.release-published"
                             title: "Fenced release publication after unique design, verification, and approval"
                             required-evidence-ids: '("ev:sdlc-release-receipt")
                             depends-on: '("sdlc.release-approved")
                             active-defeaters: (if approval-live? '() '(fenced-effect-requires-human-approval))
                             premise-ids: (list cut-premise)))))
         (live-evidence
          (append
           (if approval-live?
             (list (make-evidence-fact "ev:sdlc-human-approval"
                                       (.o (kind := 'human-approval) (change-id := change-id))
                                       cut: cut-index
                                       premise-ids: (list cut-premise)
                                       origin-tier: 'user-intent))
             '())
           (if release-published?
             (list (make-evidence-fact "ev:sdlc-release-receipt"
                                       (.o (kind := 'sdlc-release-receipt) (change-id := change-id))
                                       cut: cut-index
                                       premise-ids: (list cut-premise)
                                       origin-tier: 'observed-fact))
             '())
           extra-evidence))
         (make-sdlc-task
          (lambda (ob ev-id)
            (make-deterministic-task-node
             (string-append "task:sdlc:" ob) ob ev-id
             (make-typed-capability-flow (string->symbol (string-append "sdlc-" ob))
               +sdlc-lifecycle-sig+
               (lambda (req)
                 (.o (kind := 'sdlc-obligation-discharged)
                     (change-id := (.get req change-id))
                     (obligation-id := (.get req obligation-id)))))
             (.o (change-id := change-id) (obligation-id := ob))
             premise-ids: (list cut-premise)
             read-footprint: (list (string->symbol ob))
             write-footprint: '()
             effect-class: 'pure-cas)))
         (det-tasks
          (append
           (if requirements-traced?
             (list (make-sdlc-task "sdlc.requirements-traced" "ev:sdlc-requirements-traced"))
             '())
           (if unique-design?
             (list (make-sdlc-task "sdlc.design-alternatives-assessed" "ev:sdlc-design-assessed"))
             '())
           (if verified?
             (list (make-sdlc-task "sdlc.verification-observed" "ev:sdlc-verification-observed"))
             '())
           (if retirement-clear?
             (list (make-sdlc-task "sdlc.retirement-impact-audited" "ev:sdlc-retirement-audited"))
             '())
           (filter-map
            (lambda (ob ev-id)
              (and (member ob observed-obligations)
                   (make-sdlc-task ob ev-id)))
            profile-extras extra-ev-ids)))
         (synthesis-holes
          (append
           (if (not verified?)
             (list (make-synthesis-hole
                    "hole:sdlc-verification-evidence"
                    "sdlc.verification-observed"
                    description: "Synthesize or attach verification checks for the current SDLC cut."
                    premise-ids: (list cut-premise)
                    max-branches: 4))
             '())
           (if (not requirements-traced?)
             (list (make-synthesis-hole
                    "hole:sdlc-requirements-trace"
                    "sdlc.requirements-traced"
                    description: "Synthesize missing requirement-to-design traceability links."
                    premise-ids: (list cut-premise)
                    max-branches: 4))
             '())
           (filter-map
            (lambda (ob)
              (and (not (member ob observed-obligations))
                   (make-synthesis-hole
                    (string-append "hole:sdlc:" ob)
                    ob
                    description: (string-append "Propose bounded evidence or patch for profile obligation " ob)
                    premise-ids: (list cut-premise)
                    max-branches: 4)))
            profile-extras)))
         (hypotheses (workflow-choice-hypotheses choice-solution)))
    (.o (:: @ (make-obligation-graph
               graph-id
               cut: cut-index
               obligations: obligations
               hypotheses: hypotheses
               evidence: live-evidence
               det-tasks: det-tasks
               synthesis-holes: synthesis-holes))
        (profile := profile)
        (change-id := change-id)
        (profile-extra-obligations := profile-extras)
        (choice-solution := choice-solution)
        (cut-premise := cut-premise))))

;;; Compute BOTH the native ASCENT obligation fixed-point frontier AND the
;;; C4 FunFlow parallel frontier plan in one pure call (`action-authorized?: #f`).
(def (workflow-reconcile-frontier
      graph
      strategy: (strategy #f)
      completed-cas: (completed-cas #f))
  (unless (obligation-graph? graph)
    (error "workflow-reconcile-frontier expects an ObligationGraph" graph))
  (let* ((strat (or strategy ParallelFrontierStrategy.))
         (frontier (ascent-reconcile-frontier graph))
         (ready-tasks (.ref frontier 'ready-deterministic-tasks))
         (funflow-plan
          (if (pair? ready-tasks)
            (plan-funflow-c4-frontier graph
                                      ready-tasks
                                      strategy: strat
                                      completed-cas: completed-cas)
            #f)))
    (.o (schema := "lambda-aitia.workflow-frontier.v1")
        (frontier := frontier)
        (funflow-plan := funflow-plan)
        (choice-solution := (opt-ref graph 'choice-solution #f))
        (frontier-mode := (.ref frontier 'frontier-mode))
        (quiescent? := (.ref frontier 'quiescent?))
        (discharged-obligations := (.ref frontier 'discharged-obligations))
        (unsatisfied-obligations := (.ref frontier 'unsatisfied-obligations))
        (blocked-on-human-obligations := (.ref frontier 'blocked-on-human-obligations))
        (ready-deterministic-tasks := ready-tasks)
        (ready-synthesis-holes := (.ref frontier 'ready-synthesis-holes))
        (refuted-hypotheses := (.ref frontier 'refuted-hypotheses))
        (unrefuted-hypotheses := (.ref frontier 'unrefuted-hypotheses))
        (epistemic-competition-status := (.ref frontier 'epistemic-competition-status))
        (action-authorized? := #f))))

;;; Evaluate EVERY bounded POO branch against EVERY active hypothesis in the
;;; graph, preserving contradictions, defeaters, and open questions without
;;; collapsing or granting authority (`action-authorized?: #f`).
(def (evaluate-branch-matrix (branches :~ list?) (hypotheses :~ list?))
  (let ((rows
         (map (lambda (br)
                (let* ((bid (.ref br 'branch-id))
                       (supports (opt-ref br 'supports-hypotheses '()))
                       (contradicts (opt-ref br 'contradicts-hypotheses '()))
                       (open-qs (opt-ref br 'open-questions '()))
                       (assessments
                        (map (lambda (h)
                               (let ((hid (.ref h 'hypothesis-id)))
                                 (.o (hypothesis-id := hid)
                                     (relation := (cond
                                                   ((member hid contradicts) 'contradicts)
                                                   ((member hid supports) 'consistent-with)
                                                   (else 'undetermined)))
                                     (active-defeaters := (.ref h 'active-defeaters))
                                     (open-questions := (append (.ref h 'open-questions) open-qs)))))
                             hypotheses)))
                  (.o (branch-id := bid)
                      (description := (opt-ref br 'description ""))
                      (hypothesis-assessments := assessments)
                      (action-authorized? := #f))))
              branches)))
    (.o (kind := 'lambda-aitia.workflow.competing-branch-matrix.v1)
        (branch-count := (length branches))
        (hypothesis-count := (length hypotheses))
        (rows := rows)
        (action-authorized? := #f))))

;;; Fail-closed oracle proposal admission + full competing-branch matrix against
;;; EVERY active hypothesis in the ObligationGraph (`action-authorized?: #f`).
(def (workflow-admit-proposal graph proposal
                              max-branches: (max-branches : :fixnum := 4))
  (unless (obligation-graph? graph)
    (error "workflow-admit-proposal expects an ObligationGraph" graph))
  (let ((pkind (opt-ref proposal 'kind #f)))
    (cond
     ((eq? pkind 'raw-single-step-tool-call)
      (.o (schema := "lambda-aitia.workflow-proposal-admission.v1")
          (admitted? := #f)
          (reason := 'raw-single-step-tool-call-forbidden)
          (proposal-kind := pkind)
          (branch-matrix := #f)
          (action-authorized? := #f)))
     ((eq? pkind 'typed-funflow-dag-patch)
      (let* ((tasks (opt-ref proposal 'tasks '()))
             (ok? (and (pair? tasks)
                       (every (lambda (t)
                                (and (deterministic-task-node? t)
                                     (flow? (.ref t 'flow))))
                              tasks))))
        (.o (schema := "lambda-aitia.workflow-proposal-admission.v1")
            (admitted? := ok?)
            (reason := (if ok? 'typed-funflow-dag-patch-admitted 'invalid-funflow-dag-patch-contract))
            (proposal-kind := pkind)
            (branch-matrix := #f)
            (action-authorized? := #f))))
     ((eq? pkind 'bounded-competing-branches)
      (let* ((branches (opt-ref proposal 'branches '()))
             (ok? (and (pair? branches)
                       (<= (length branches) max-branches)
                       (every (lambda (b) (and (object? b) (.slot? b 'branch-id))) branches)))
             (matrix (and ok? (evaluate-branch-matrix branches (.ref graph 'hypotheses)))))
        (.o (schema := "lambda-aitia.workflow-proposal-admission.v1")
            (admitted? := ok?)
            (reason := (if ok? 'bounded-competing-branches-admitted 'unbounded-or-empty-competing-branches))
            (proposal-kind := pkind)
            (branch-matrix := matrix)
            (action-authorized? := #f))))
     (else
      (.o (schema := "lambda-aitia.workflow-proposal-admission.v1")
          (admitted? := #f)
          (reason := 'unknown-oracle-proposal-kind)
          (proposal-kind := pkind)
          (branch-matrix := #f)
          (action-authorized? := #f))))))

(def (execute-deterministic-task (runner :~ object?) (graph :~ obligation-graph?) (task :~ object?))
  (let* ((tid (.ref task 'task-id))
         (ob-id (.ref task 'obligation-id))
         (ev-id (.ref task 'produces-evidence-id))
         (pdig (obligation-graph-premise-digest graph ob-id (.ref task 'premise-ids)))
         (res (governed-funflow-run
               runner
               (.ref task 'flow)
               (.ref task 'input)
               idempotency-key: (opt-ref task 'idempotency-key #f)
               idempotency-commits: (opt-ref task 'idempotency-commits '())
               sandbox-override: (opt-ref task 'sandbox-profile #f)
               env-digest-override: (opt-ref task 'env-digest #f)))
         (ev (make-evidence-fact
              ev-id
              (.ref res 'value)
              cut: (.ref graph 'cut)
              premise-ids: (.ref task 'premise-ids)
              origin-tier: 'observed-fact))
         (g1 (obligation-graph-with-evidence graph ev)))
    (obligation-graph-mark-task-completed g1 tid pdig)))

;;; Single incremental ASCENT + FunFlow reconciliation step (`reconcile-once` semantics).
(def (workflow-reconcile-step
      (graph :~ obligation-graph?)
      oracle-fn: (oracle-fn #f)
      funflow-runner: (funflow-runner #f)
      dag-strategy: (dag-strategy #f)
      completed-cas: (completed-cas #f))
  (let* ((strat (or dag-strategy ParallelFrontierStrategy.))
         (runner (or funflow-runner (workflow-make-pure-runner)))
         (frontier (ascent-reconcile-frontier graph))
         (mode (.ref frontier 'frontier-mode)))
    (cond
     ((eq? mode 'quiescent-fixed-point)
      (.o (graph := graph)
          (frontier := frontier)
          (mode := mode)
          (quiescent? := #t)
          (llm-calls-used := 0)
          (det-tasks-executed := 0)
          (action-authorized? := #f)))
     ((eq? mode 'blocked-on-governance)
      (let ((g1 (obligation-graph-add-human-inbox
                 graph
                 (.o (kind := 'governance-blocked)
                     (cut := (.ref graph 'cut))
                     (obligations := (.ref frontier 'blocked-on-human-obligations))))))
        (.o (graph := g1)
            (frontier := frontier)
            (mode := mode)
            (quiescent? := #t)
            (llm-calls-used := 0)
            (det-tasks-executed := 0)
            (action-authorized? := #f))))
     ((eq? mode 'dispatch-deterministic-funflow)
      (let* ((ready-tasks (.ref frontier 'ready-deterministic-tasks))
             (plan (plan-funflow-c4-frontier graph
                                             ready-tasks
                                             strategy: strat
                                             completed-cas: completed-cas))
             (batch (if (.ref plan 'valid?) (.ref plan 'parallel-batch) '()))
             (next-graph
              (let loop ((ts batch) (g graph))
                (if (null? ts)
                  g
                  (loop (cdr ts) (execute-deterministic-task runner g (car ts)))))))
        (.o (graph := next-graph)
            (frontier := frontier)
            (funflow-plan := plan)
            (mode := mode)
            (quiescent? := (null? batch))
            (llm-calls-used := 0)
            (det-tasks-executed := (length batch))
            (action-authorized? := #f))))
     ((eq? mode 'invoke-typed-synthesis-oracle)
      (let* ((hole (car (.ref frontier 'ready-synthesis-holes)))
             (hyps (.ref frontier 'unrefuted-hypotheses)))
        (if (not (procedure? oracle-fn))
          ;; Pause cleanly at the synthesis frontier without consuming the hole,
          ;; so external AI-Native Mixed-Initiative callers receive live repairTasks.
          (let ((g-inbox (obligation-graph-add-human-inbox
                          graph
                          (.o (kind := 'synthesis-hole-no-oracle)
                              (hole-id := (.ref hole 'hole-id))))))
            (.o (graph := g-inbox)
                (frontier := frontier)
                (mode := mode)
                (quiescent? := #t)
                (llm-calls-used := 0)
                (det-tasks-executed := 0)
                (action-authorized? := #f)))
          (let* ((g-marked (obligation-graph-mark-hole-attempted graph hole))
                 (proposal (oracle-fn hole frontier hyps))
                 (checked (and proposal
                               (workflow-admit-proposal
                                g-marked proposal
                                max-branches: (opt-ref hole 'max-branches 4)))))
            (cond
             ((not (and checked (.get checked admitted?)))
              (let ((g-inbox (obligation-graph-add-human-inbox
                              g-marked
                              (.o (kind := 'oracle-proposal-rejected)
                                  (hole-id := (.ref hole 'hole-id))
                                  (reason := (if checked (.get checked reason) 'oracle-returned-empty))))))
                (.o (graph := g-inbox)
                    (frontier := frontier)
                    (mode := mode)
                    (quiescent? := #f)
                    (llm-calls-used := 1)
                    (det-tasks-executed := 0)
                    (proposal-admission := checked)
                    (action-authorized? := #f))))
             ((eq? (.get checked proposal-kind) 'typed-funflow-dag-patch)
              (let ((g-patched (obligation-graph-with-tasks g-marked (.ref proposal 'tasks))))
                (.o (graph := g-patched)
                    (frontier := frontier)
                    (mode := mode)
                    (quiescent? := #f)
                    (llm-calls-used := 1)
                    (det-tasks-executed := 0)
                    (proposal-admission := checked)
                    (action-authorized? := #f))))
             (else
              (let ((g-matrix (obligation-graph-record-branch-matrix
                               g-marked (.get checked branch-matrix))))
                (.o (graph := g-matrix)
                    (frontier := frontier)
                    (mode := mode)
                    (quiescent? := #f)
                    (llm-calls-used := 1)
                    (det-tasks-executed := 0)
                    (proposal-admission := checked)
                    (action-authorized? := #f)))))))))
     (else
      (error "unknown ASCENT frontier mode" mode)))))

;;; Converge an ObligationGraph to fixed-point quiescence with bounded steps.
(def (workflow-reconcile
      (graph :~ obligation-graph?)
      oracle-fn: (oracle-fn #f)
      funflow-runner: (funflow-runner #f)
      dag-strategy: (dag-strategy #f)
      completed-cas: (completed-cas #f))
  (let ((runner (or funflow-runner (workflow-make-pure-runner)))
        (max-steps (opt-ref graph 'max-reconcile-steps 32)))
    (let loop ((g graph) (steps 0) (llm-calls 0) (det-tasks 0))
      (if (>= steps max-steps)
        (.o (graph := g)
            (final-frontier := (ascent-reconcile-frontier g))
            (quiescent? := #f)
            (steps := steps)
            (total-llm-calls := llm-calls)
            (total-det-tasks := det-tasks)
            (action-authorized? := #f))
        (let ((step (workflow-reconcile-step
                     g
                     oracle-fn: oracle-fn
                     funflow-runner: runner
                     dag-strategy: dag-strategy
                     completed-cas: completed-cas)))
          (if (.get step quiescent?)
            (.o (graph := (.get step graph))
                (final-frontier := (ascent-reconcile-frontier (.get step graph)))
                (quiescent? := #t)
                (steps := (+ steps 1))
                (total-llm-calls := (+ llm-calls (.get step llm-calls-used)))
                (total-det-tasks := (+ det-tasks (.get step det-tasks-executed)))
                (action-authorized? := #f))
            (loop (.get step graph)
                  (+ steps 1)
                  (+ llm-calls (.get step llm-calls-used))
                  (+ det-tasks (.get step det-tasks-executed)))))))))

;;; Event-driven incremental reconciliation over bitemporal events.
(def (workflow-reconcile-events
      (graph :~ obligation-graph?) (events :~ list?)
      oracle-fn: (oracle-fn #f)
      funflow-runner: (funflow-runner #f)
      dag-strategy: (dag-strategy #f)
      completed-cas: (completed-cas #f))
  (let ((runner (or funflow-runner (workflow-make-pure-runner))))
    (let loop ((evts events) (g graph) (reports '()))
      (if (null? evts)
        (.o (graph := g)
            (final-frontier := (ascent-reconcile-frontier g))
            (reports := (reverse reports))
            (action-authorized? := #f))
        (let* ((g1 (obligation-graph-apply-event g (car evts)))
               (rep (workflow-reconcile g1
                                        oracle-fn: oracle-fn
                                        funflow-runner: runner
                                        dag-strategy: dag-strategy
                                        completed-cas: completed-cas)))
          (loop (cdr evts) (.get rep graph) (cons rep reports)))))))

;;; Selective bitemporal premise retraction when the workspace cut changes.
(def (workflow-retract-premise graph (premise-id : :string) new-cut: (new-cut #f))
  (unless (obligation-graph? graph)
    (error "workflow-retract-premise expects an ObligationGraph" graph))
  (let ((next-cut (or new-cut (+ 1 (.ref graph 'cut)))))
    (obligation-graph-apply-event
     graph
     (.o (event-kind := 'premise-retracted)
         (premise-id := premise-id)
         (cut := next-cut)))))
