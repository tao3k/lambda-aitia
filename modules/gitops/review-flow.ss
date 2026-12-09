;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; FunFlow Choice + Native Lean-Verified `gerbil-ascent` Finite-Choice Review Engine
;;; (`aitia review [plan.sexp | plan.json | repo | --tool-schema]` / Marlin gRPC `StepReview`).
;;;
;;; Phase 1 Optimizations:
;;;   1. Cross-round `FunflowCasStore`-style cache keyed by `(context-digest, rule-packs, staged-only)`
;;;      so repeat turns over unchanged diffs hit CAS (`shared-prefix-cas-hit?: #t`).
;;;   2. Extended zero-`eval` S-expr `(aitia-review-plan ...)` parser supporting
;;;      `(formal-model ...)`, `(ai-lens-report ...)`, `(check ...)`, and `(depends-on ...)`
;;;      with pre-execution DFS/SCC cycle detection (`acyclic?: #f` -> 0 worlds fail-closed).
;;;   3. Built-in DE Formal Library Catalog Recommender (37 Quint models + 54 Lean SM17-SM37
;;;      modules) projecting repo-aware `recommended-formal-models` and tailored `sexp-plan-template`.
;;;   4. Token-budgeted progressive disclosure: Turn 1 (or invalid plan) emits `dsl-grammar` +
;;;      repo-tailored `sexp-plan-template` + `recommended-formal-models`; Turn 2+ valid plans
;;;      omit bulky grammar/templates by default (saving ~60% tokens).
;;;   5. Single-source-of-truth `gitops-review-tool-schema` projecting the exact JSON Schema
;;;      `ModelToolDefinition` (`aitia_review_step`) for Marlin & native LLM tool calling.

(import (only-in :clan/poo/object .def .get .o .ref .slot? object?)
        (only-in :gerbil/core string-contains string-join string-suffix?)
        (only-in :std/list/list delete-duplicates/hash filter filter-map)
        (only-in :gerbil-ascent/program/api
                 relational-program
                 gerbil-ascent-evaluate-program
                 relational-choice-program
                 relational-choice-solve
                 relational-program-query)
        (only-in "../../interface.ss" DeDefaultConfig DeVerificationMonitoring)
        "diff-governance.ss"
        "sidecar-audit.ss")

(export FunflowChoiceBranch.
        FunflowReviewFrontier.
        strong-refutation-evidence?
        evaluate-coding-review-progress
        parse-review-plan-sexp
        recommend-de-formal-models
        gitops-review-tool-schema
        gitops-review-flow-step)

(def (opt-slot obj (key : :symbol) default)
  (if (and (object? obj) (.slot? obj key))
    (.ref obj key)
    default))

(def (non-empty-string? value) => :boolean
  (if (and (string? value) (> (string-length value) 0)) #t #f))

(def (nullable-string? value) => :boolean
  (if (or (not value) (string? value)) #t #f))

(def (str-has? hay needle) => :boolean
  (if (and (string? hay) (string? needle) (> (string-length needle) 0)
           (string-contains hay needle))
    #t #f))

(def (as-sym value) => :symbol
  (cond
   ((symbol? value) (using (value :- :symbol) value))
   ((string? value) (string->symbol (using (value :- :string) value)))
   (else
    (error "expected symbol or string for ASCENT Finite-Choice scalar" value)
    'unknown)))

(def (sym->str value) => :string
  (cond
   ((symbol? value) (symbol->string value))
   ((string? value) (using (value :- :string) value))
   (else "")))

(def (first-choice-value (rows :~ list?))
  (and (pair? rows) (pair? (car rows)) (pair? (cdar rows))
       (cadar rows)))

(def (first-derivation-kind (provenance-steps :~ list?))
  (and (pair? provenance-steps) (pair? (car provenance-steps))
       (caar provenance-steps)))

;; ── Cross-Round FunFlow Shared-Prefix CAS Store (Bounded, Thread-Safe) ─────

(def +review-cas-mutex+ (make-mutex 'review-diff-cas))
(def +review-cas-table+ (make-hash-table))
(def +review-cas-max-entries+ 64)

;; ── Pure-Scheme Per-Session Sticky AI DE Config & ASCENT Overlay Store ───
;; Fail-closed: NEVER pre-populates on Turn 1 and NEVER caches rejected configs
;; or anti-downgrade-violating ASCENT overlays. Owned 100% in Scheme so Rust
;; hosts stay thin (forwarding only an opaque `sessionId`).
(def +review-sticky-mutex+ (make-mutex 'review-sticky-session))
(def +review-sticky-table+ (make-hash-table))
(def +review-sticky-max-entries+ 64)

(def (sticky-session-lookup (session-id :~ nullable-string?))
  (if (not (non-empty-string? session-id))
    #f
    (with-lock +review-sticky-mutex+
      (lambda () (hash-get +review-sticky-table+ session-id)))))

(def (sticky-session-update! (session-id :~ nullable-string?)
                             (update-de? : :boolean) cfg-org cfg-sexp cfg-json
                             (update-ascent? : :boolean) asc-org asc-sexp
                             (new-observed-ev '())
                             (new-evidence-chain #f))
  (when (and (non-empty-string? session-id)
             (or update-de? update-ascent? (pair? new-observed-ev) new-evidence-chain))
    (with-lock +review-sticky-mutex+
      (lambda ()
        (when (and (>= (hash-length +review-sticky-table+) +review-sticky-max-entries+)
                   (not (hash-get +review-sticky-table+ session-id)))
          (hash-clear! +review-sticky-table+))
        (let* ((prev (hash-get +review-sticky-table+ session-id))
               (next-cfg-org (if update-de? cfg-org (and prev (hash-get prev 'cfg-org))))
               (next-cfg-sexp (if update-de? cfg-sexp (and prev (hash-get prev 'cfg-sexp))))
               (next-cfg-json (if update-de? cfg-json (and prev (hash-get prev 'cfg-json))))
               (next-asc-org (if update-ascent? asc-org (and prev (hash-get prev 'asc-org))))
               (next-asc-sexp (if update-ascent? asc-sexp (and prev (hash-get prev 'asc-sexp))))
               (prev-ev (or (and prev (hash-get prev 'observed-ev)) '()))
               (next-ev (delete-duplicates/hash (append prev-ev new-observed-ev)))
               (next-ev-chain (or new-evidence-chain (and prev (hash-get prev 'evidence-chain))))
               (rec (make-hash-table)))
          (hash-put! rec 'cfg-org next-cfg-org)
          (hash-put! rec 'cfg-sexp next-cfg-sexp)
          (hash-put! rec 'cfg-json next-cfg-json)
          (hash-put! rec 'asc-org next-asc-org)
          (hash-put! rec 'asc-sexp next-asc-sexp)
          (hash-put! rec 'observed-ev next-ev)
          (hash-put! rec 'evidence-chain next-ev-chain)
          (hash-put! +review-sticky-table+ session-id rec))))))

(def (rule-packs-cache-key (packs :~ list?)) => :list
  (map (lambda (p)
         (list (opt-slot p 'pack-id "")
               (opt-slot p 'subdomain "")
               (map (lambda (r)
                      (list (opt-slot r 'rule-id "")
                            (opt-slot r 'languages '())
                            (opt-slot r 'tokens-all '())))
                    (opt-slot p 'rules '()))))
       packs))

(def (cached-diff-defense-audit
      ctx-digest (base-ref : :string) (staged-only? : :boolean)
      (staged-diff : :string) (unstaged-diff : :string) (base-ref-diff : :string)
      (rule-packs :~ list?) (funflow-receipts :~ list?))
  (let* ((key (and (non-empty-string? ctx-digest)
                   (list ctx-digest
                         base-ref
                         staged-only?
                         staged-diff
                         unstaged-diff
                         base-ref-diff
                         (rule-packs-cache-key rule-packs)
                         (length funflow-receipts))))
         (hit (and key
                   (with-lock +review-cas-mutex+
                     (lambda () (hash-get +review-cas-table+ key))))))
    (if hit
      (values hit #t)
      (let ((res (gitops-diff-defense-audit
                  (.o (base-ref := base-ref)
                      (staged-only? := staged-only?)
                      (staged-diff := staged-diff)
                      (unstaged-diff := unstaged-diff)
                      (base-ref-diff := base-ref-diff)
                      (rule-packs := rule-packs)
                      (funflow-receipts := funflow-receipts)))))
        (when key
          (with-lock +review-cas-mutex+
            (lambda ()
              (when (>= (hash-length +review-cas-table+) +review-cas-max-entries+)
                (hash-clear! +review-cas-table+))
              (hash-put! +review-cas-table+ key res))))
        (values res #f)))))

;; ── Prototypes ─────────────────────────────────────────────────────────────

(.def FunflowChoiceBranch.
  kind: 'lambda-aitia.funflow-choice-branch.v1
  choice-id: ""
  effect-class: "pure-cas"
  title: ""
  why-open: ""
  admitted?: #t
  constraints: '()
  template: #f
  action-authorized?: #f)

(.def FunflowReviewFrontier.
  schema: "lambda-aitia.funflow-choice-frontier.v1"
  engine-owner: "scheme-poo-ascent-funflow"
  single-entrypoint: "aitia review"
  grpc-entrypoint: "StepReview"
  action-authorized?: #f)

(def (make-choice-branch
      choice-id: cid
      effect-class: eff
      title: title
      why-open: why
      admitted?: (admitted? : :boolean := #t)
      constraints: (constraints :~ list? := '())
      template: (template :~ object? := (.o)))
  (using ((cid :- :string) (eff :- :string) (title :- :string) (why :- :string))
    (.o (:: @ FunflowChoiceBranch.)
        (choice-id := cid)
        (effect-class := eff)
        (title := title)
        (why-open := why)
        (admitted? := (and admitted? #t))
        (constraints := constraints)
        (template := template)
        (action-authorized? := #f))))

;; ── DE Formal Library Recommender (Declaratively Delegated to :deterministic-engineering) ─

(def (take-at-most (xs :~ list?) (cap : :fixnum))
  (if (<= (length xs) cap)
    xs
    (let loop ((rest xs) (n cap) (acc '()))
      (if (or (<= n 0) (null? rest))
        (reverse acc)
        (loop (cdr rest) (- n 1) (cons (car rest) acc))))))

(def (recommend-de-formal-models
      (target-repo : :string) (changed-paths :~ list?)
      (open-edb-signals :~ list? := '()) (yuanxu-init-sexp #f)
      (yuanxu-init-source : :string := "init.ss")) => :list
  (let* ((project-fn (.get DeVerificationMonitoring project-monitoring))
         (proj (project-fn
                yuanxu-init-sexp: yuanxu-init-sexp
                yuanxu-init-source: yuanxu-init-source
                target-repo: target-repo
                changed-paths: changed-paths
                open-edb-signals: open-edb-signals))
         (recs (.get proj recommended-formal-models))
         (cap (if (.get proj explicit-selection?) 8 4)))
    (take-at-most recs cap)))

;; ── Pre-Execution DAG Cycle Check on `(depends-on a b)` ────────────────────

(def (dag-has-cycle? (edges :~ list?)) => :boolean
  ;; edges: list of (from . to)
  (let ((adj (make-hash-table))
        (nodes '())
        (state (make-hash-table))) ;; 0=unvisited, 1=visiting, 2=done
    (for-each
     (lambda (e)
       (let ((u (car e)) (v (cdr e)))
         (set! nodes (cons u (cons v nodes)))
         (hash-put! adj u (cons v (or (hash-get adj u) '())))))
     edges)
    (letrec ((dfs
              (lambda (u)
                (let ((st (or (hash-get state u) 0)))
                  (cond
                   ((= st 1) #t)
                   ((= st 2) #f)
                   (else
                    (hash-put! state u 1)
                    (let ((cyc (ormap dfs (or (hash-get adj u) '()))))
                      (hash-put! state u 2)
                      cyc)))))))
      (if (ormap dfs (delete-duplicates/hash nodes)) #t #f))))

;; ── Pure-Datum S-Expression Scenario Plan Parser (ZERO eval!) ──────────────

(def (sexp-string-list (elems :~ list?)) => :list
  (filter non-empty-string?
          (map (lambda (x)
                 (cond ((string? x) x)
                       ((symbol? x) (symbol->string x))
                       (else "")))
               elems)))

(def (parse-sexp-rule form)
  (if (not (and (pair? form) (eq? (car form) 'rule) (pair? (cdr form))))
    #f
    (let* ((rid (sym->str (cadr form)))
           (clauses (cddr form))
           (langs '("*"))
           (toks-all '())
           (toks-any '())
           (forbid-unless '())
           (hclass "subdomain-invariant-violation")
           (detail (string-append "Scenario rule `" rid "` violated"))
           (c2 "Satisfy scenario invariant explicitly with typed contract and witness."))
      (for-each
       (lambda (cl)
         (when (pair? cl)
           (case (car cl)
             ((languages) (set! langs (sexp-string-list (cdr cl))))
             ((tokens-all) (set! toks-all (sexp-string-list (cdr cl))))
             ((tokens-any) (set! toks-any (sexp-string-list (cdr cl))))
             ((forbid-unless) (set! forbid-unless (sexp-string-list (cdr cl))))
             ((class hallucination-class)
              (when (pair? (cdr cl)) (set! hclass (sym->str (cadr cl)))))
             ((detail) (when (pair? (cdr cl)) (set! detail (sym->str (cadr cl)))))
             ((c2 c2-replacement) (when (pair? (cdr cl)) (set! c2 (sym->str (cadr cl))))))))
       clauses)
      (.o (rule-id := rid)
          (hallucination-class := hclass)
          (languages := (if (null? langs) '("*") langs))
          (match-mode := "code-only")
          (tokens-all := toks-all)
          (tokens-any := toks-any)
          (forbid-unless := forbid-unless)
          (exclude-test-files? := #f)
          (anti-pattern-id := "AP-SUBDOMAIN")
          (detail := detail)
          (c2-replacement := c2)
          (anti-evasion-warning := "Declarative plan rules are strictly additive; core DE G2 floor stays immutable.")))))

(def (parse-sexp-rule-pack form)
  (if (not (and (pair? form) (eq? (car form) 'rule-pack) (>= (length form) 3)))
    #f
    (let* ((pack-id (sym->str (cadr form)))
           (subdomain (sym->str (caddr form)))
           (rules (filter-map parse-sexp-rule (cdddr form))))
      (.o (pack-id := pack-id)
          (subdomain := subdomain)
          (version := "1.0.0")
          (source-mode := "ephemeral-ai-proposed")
          (rules := rules)))))

(def +strong-refutation-evidence-kinds+
  '("differential-o0-o1"
    "compiler-rejection"
    "quint-soundness-invariant"
    "lean-soundness-theorem"
    "native-unit-test-probe"
    "aitia-9layer-witness"
    "live-weaver-dual-witness"
    "repro-witness"
    "trace-conformance"
    "certified-dossier"
    "git-blob-unchanged"))

(def (%review-hex-char? (ch : :char)) => :boolean
  (if (or (and (char>=? ch #\0) (char<=? ch #\9))
          (and (char>=? ch #\a) (char<=? ch #\f))
          (and (char>=? ch #\A) (char<=? ch #\F)))
    #t #f))

(def (%review-strong-sha256? x) => :boolean
  (if (and (string? x)
           (>= (string-length x) 71)
           (string=? (substring x 0 7) "sha256:")
           (let loop ((i 7) (n (string-length x)))
             (cond
              ((>= i n) #t)
              ((%review-hex-char? (string-ref x i)) (loop (+ i 1) n))
              (else #f))))
    #t #f))

(def (strong-refutation-evidence? kind digest) => :boolean
  (if (and (%review-strong-sha256? digest)
           (member (string-downcase (sym->str kind)) +strong-refutation-evidence-kinds+))
    #t #f))

(def (parse-sexp-probe form)
  ;; Supports:
  ;;   (probe "<branch>" supports|refutes|inconclusive "<detail>")
  ;;   (probe "<branch>" refutes "<detail>" (evidence-kind "differential-o0-o1") (evidence-digest "sha256:..."))
  (if (not (and (pair? form) (eq? (car form) 'probe) (>= (length form) 3)))
    #f
    (let* ((branch (sym->str (cadr form)))
           (verdict (sym->str (caddr form)))
           (rest (cdddr form))
           (detail "")
           (ev-kind "")
           (ev-digest ""))
      (for-each
       (lambda (item)
         (cond
          ((and (pair? item) (pair? (cdr item)))
           (case (car item)
             ((evidence-kind kind) (set! ev-kind (sym->str (cadr item))))
             ((evidence-digest witness-digest digest) (set! ev-digest (sym->str (cadr item))))
             ((detail) (set! detail (sym->str (cadr item))))))
          ((and (equal? detail "") (or (string? item) (symbol? item)))
           (set! detail (sym->str item)))))
       rest)
      (.o (branch := branch)
          (verdict := verdict)
          (detail := detail)
          (evidence-kind := ev-kind)
          (evidence-digest := ev-digest)))))

(def (parse-sexp-formal-model form (ctx-digest : :string))
  ;; (formal-model "<id>" (mode "upstream-library-reuse") (library "@deterministic-engineering/quint-models") (resolver-digest "sha256:...") (countermodel-verified #t) (proof-clean #t) (passed #t) (sidecar-vault #t))
  (if (not (and (pair? form) (eq? (car form) 'formal-model) (pair? (cdr form))))
    #f
    (let ((mid (sym->str (cadr form)))
          (mode "upstream-library-reuse")
          (lib "@deterministic-engineering/quint-models")
          (res-digest "")
          (cm? #f)
          (clean? #t)
          (passed? #t)
          (vault? #t))
      (for-each
       (lambda (cl)
         (when (and (pair? cl) (pair? (cdr cl)))
           (case (car cl)
             ((mode) (set! mode (sym->str (cadr cl))))
             ((library library-package) (set! lib (sym->str (cadr cl))))
             ((resolver-digest) (set! res-digest (sym->str (cadr cl))))
             ((countermodel-verified) (set! cm? (eq? (cadr cl) #t)))
             ((proof-clean) (set! clean? (eq? (cadr cl) #t)))
             ((passed) (set! passed? (eq? (cadr cl) #t)))
             ((sidecar-vault stored-in-sidecar-vault) (set! vault? (eq? (cadr cl) #t))))))
       (cddr form))
      (.o (model-id := mid)
          (mode := mode)
          (library-package := lib)
          (resolver-digest := res-digest)
          (context-digest := ctx-digest)
          (countermodel-verified? := cm?)
          (proof-clean? := clean?)
          (passed? := passed?)
          (stored-in-sidecar-vault? := vault?)))))

(def (parse-sexp-ai-report form (ctx-digest : :string))
  ;; (ai-lens-report "<lens>" (provider "...") (model-id "...") (prompt-digest "sha256:...") (engine "marlin-agent-core"))
  (if (not (and (pair? form) (eq? (car form) 'ai-lens-report) (pair? (cdr form))))
    #f
    (let ((lens (sym->str (cadr form)))
          (provider "host-llm")
          (model-id "")
          (prompt-digest "")
          (engine "native-ai-environment"))
      (for-each
       (lambda (cl)
         (when (and (pair? cl) (pair? (cdr cl)))
           (case (car cl)
             ((provider) (set! provider (sym->str (cadr cl))))
             ((model-id) (set! model-id (sym->str (cadr cl))))
             ((prompt-digest prompt-template-digest) (set! prompt-digest (sym->str (cadr cl))))
             ((engine engine-binding) (set! engine (sym->str (cadr cl)))))))
       (cddr form))
      (.o (lens := lens)
          (engine-binding := engine)
          (provider := provider)
          (model-id := model-id)
          (prompt-template-digest := prompt-digest)
          (context-digest := ctx-digest)
          (epistemic-status := "hypothesized")
          (findings := '())
          (action-authorized? := #f)))))

(def (parse-review-plan-sexp (text : :string) (ctx-digest : :string := ""))
  (let ((parsed
         (with-catch
          (lambda (e) (cons 'parse-error (object->string e)))
          (lambda ()
            (let* ((port (open-input-string text))
                   (datum (read port)))
              (if (and (pair? datum) (eq? (car datum) 'aitia-review-plan))
                (cons 'ok (cdr datum))
                (cons 'parse-error "Expected top-level `(aitia-review-plan ...)` S-expression")))))))
    (if (not (eq? (car parsed) 'ok))
      (.o (valid? := #f)
          (error := (cdr parsed))
          (core-floor-violation? := #f)
          (acyclic? := #t)
          (scenario := "")
          (repo := #f)
          (base-ref := #f)
          (disclosure := #f)
          (required-lenses := '())
          (open-branches := '())
          (refuted-branches := '())
          (probes := '())
          (rule-packs := '())
          (formal-models := '())
          (ai-reports := '())
          (failed-checks := '())
          (dep-edges := '()))
      (let ((scenario "unnamed-scenario")
            (repo #f)
            (base-ref #f)
            (disclosure #f)
            (required-lenses '())
            (open-branches '())
            (refuted-branches '())
            (probes '())
            (rule-packs '())
            (formal-models '())
            (ai-reports '())
            (failed-checks '())
            (dep-edges '())
            (floor-violation? #f)
            (violation-reason #f))
        (for-each
         (lambda (clause)
           (when (pair? clause)
             (case (car clause)
               ((scenario) (when (pair? (cdr clause)) (set! scenario (sym->str (cadr clause)))))
               ((repo) (when (pair? (cdr clause)) (set! repo (sym->str (cadr clause)))))
               ((base-ref) (when (pair? (cdr clause)) (set! base-ref (sym->str (cadr clause)))))
               ((disclosure) (when (pair? (cdr clause)) (set! disclosure (sym->str (cadr clause)))))
               ((required-lenses) (set! required-lenses (sexp-string-list (cdr clause))))
               ((open-branches) (set! open-branches (append open-branches (sexp-string-list (cdr clause)))))
               ((refuted-branches) (set! refuted-branches (append refuted-branches (sexp-string-list (cdr clause)))))
               ((probes) (set! probes (append probes (filter-map parse-sexp-probe (cdr clause)))))
               ((probe) (let ((p (parse-sexp-probe clause)))
                          (when p (set! probes (append probes (list p))))))
               ((rule-pack) (let ((rp (parse-sexp-rule-pack clause)))
                              (when rp (set! rule-packs (append rule-packs (list rp))))))
               ((formal-model) (let ((fm (parse-sexp-formal-model clause ctx-digest)))
                                 (when fm (set! formal-models (append formal-models (list fm))))))
               ((ai-lens-report) (let ((ar (parse-sexp-ai-report clause ctx-digest)))
                                   (when ar (set! ai-reports (append ai-reports (list ar))))))
               ((depends-on)
                (when (>= (length clause) 3)
                  (set! dep-edges (cons (cons (sym->str (cadr clause)) (sym->str (caddr clause))) dep-edges))))
               ((check)
                (when (and (>= (length clause) 3)
                           (not (equal? (sym->str (caddr clause)) "passed")))
                  (set! failed-checks (cons (sym->str (cadr clause)) failed-checks))))
               ((disable-core-floor skip-g2 authorize-action fenced-in-prefix eval)
                (set! floor-violation? #t)
                (set! violation-reason
                      (string-append "Forbidden declarative plan clause `"
                                     (symbol->string (car clause))
                                     "`: LLM plans are strictly monotone and cannot weaken closed invariants or authorize effects"))))))
         (cdr parsed))
        (let* ((acyclic? (not (dag-has-cycle? dep-edges)))
               (err-msg (or violation-reason
                            (and (not acyclic?)
                                 "Cyclic `(depends-on ...)` dependency graph rejected before execution"))))
          (.o (valid? := (and (not floor-violation?) acyclic?))
              (error := err-msg)
              (core-floor-violation? := (or floor-violation? (not acyclic?)))
              (acyclic? := acyclic?)
              (scenario := scenario)
              (repo := repo)
              (base-ref := base-ref)
              (disclosure := disclosure)
              (required-lenses := required-lenses)
              (open-branches := (delete-duplicates/hash open-branches))
              (refuted-branches := (delete-duplicates/hash refuted-branches))
              (probes := probes)
              (rule-packs := rule-packs)
              (formal-models := formal-models)
              (ai-reports := ai-reports)
              (failed-checks := (reverse failed-checks))
              (dep-edges := (reverse dep-edges))))))))

;; ── Stratified ASCENT Coding-Review Progress, No-Backtracking & Strong-Evidence Gate ──

(def (%review-sorted-unique-strings (xs : :list)) => :list
  (list-sort string<? (delete-duplicates/hash (filter non-empty-string? xs))))

(def (%review-index-strings (items : :list))
  (let* ((uniq (%review-sorted-unique-strings items))
         (str->i (make-hash-table))
         (i->str (make-vector (length uniq))))
    (let loop ((i 0) (rest uniq))
      (when (pair? rest)
        (hash-put! str->i (car rest) i)
        (vector-set! i->str i (car rest))
        (loop (+ i 1) (cdr rest))))
    (values str->i i->str)))

(def (%review-hash-or-slot obj (str-key : :string) (sym-key : :symbol) default)
  (cond
   ((hash-table? obj)
    (if (hash-key? obj str-key) (hash-get obj str-key) default))
   ((object? obj)
    (opt-slot obj sym-key default))
   (else default)))

(def (%review-listify raw) => :list
  (cond
   ((list? raw) raw)
   ((vector? raw) (vector->list raw))
   (else '())))

(def (%review-entry-weak-code entry (req-strong-refut? : :boolean) (req-strong-all? : :boolean))
  ;; 0=strong, 1=weak-prose-only, 2=missing-strong-witness-digest, 3=unrecognized-evidence-kind
  (let* ((status-str (string-downcase (sym->str (%review-hash-or-slot entry "status" 'status "verified"))))
         (dir-raw (%review-hash-or-slot entry "direction" 'direction #f))
         (dir-str (if dir-raw
                    (string-downcase (sym->str dir-raw))
                    (if (member status-str '("refuted-sound" "wrong-direction-refuted" "wrong-direction"))
                      "wrong-direction-refuted"
                      "verified")))
         (strg-str (string-downcase (sym->str (%review-hash-or-slot entry "evidenceStrength" 'evidence-strength "strong-executable"))))
         (evk-str (string-downcase (sym->str (%review-hash-or-slot entry "evidenceKind" 'evidence-kind "certified-dossier"))))
         (wdig (sym->str (%review-hash-or-slot entry "witnessDigest" 'witness-digest "")))
         (wrong-dir? (equal? dir-str "wrong-direction-refuted"))
         (needs-witness? (or req-strong-all? (and wrong-dir? req-strong-refut?)))
         (strong-strg? (if (member strg-str '("strong-executable" "strong-formal" "strong-dual")) #t #f)))
    (values
     wrong-dir?
     dir-str
     evk-str
     wdig
     (cond
      ((not strong-strg?) 1)
      ((and needs-witness? (not (%review-strong-sha256? wdig))) 2)
      ((and needs-witness? (not (member evk-str +strong-refutation-evidence-kinds+))) 3)
      (else 0)))))

(def (evaluate-coding-review-progress ev-chain (fallback-requested-subjects : :list))
  (let* ((prior-raw (%review-listify (%review-hash-or-slot ev-chain "priorEntries" 'prior-entries '())))
         (state-raw
          (let ((ss (%review-listify (%review-hash-or-slot ev-chain "subjectStates" 'subject-states '()))))
            (if (pair? ss)
              ss
              (%review-listify (%review-hash-or-slot ev-chain "currentSubjects" 'current-subjects '())))))
         (cand-raw (filter non-empty-string?
                           (map sym->str (%review-listify (%review-hash-or-slot ev-chain "candidateSubjects" 'candidate-subjects '())))))
         (req-explicit (filter non-empty-string?
                               (map sym->str (%review-listify (%review-hash-or-slot ev-chain "requestedSubjects" 'requested-subjects '())))))
         (requested-subjects (if (pair? req-explicit)
                               req-explicit
                               (filter non-empty-string? fallback-requested-subjects)))
         (loc-raw (%review-hash-or-slot ev-chain "subjectLocWeights" 'subject-loc-weights #f))
         (pol-raw (%review-hash-or-slot ev-chain "policy" 'policy #f))
         (skip-covered? (if pol-raw (not (eq? (%review-hash-or-slot pol-raw "skipCoveredUnchanged" 'skip-covered-unchanged? #t) #f)) #t))
         (reopen-change? (if pol-raw (not (eq? (%review-hash-or-slot pol-raw "reopenOnDigestChange" 'reopen-on-digest-change? #t) #f)) #t))
         (reopen-dirty? (if pol-raw (not (eq? (%review-hash-or-slot pol-raw "reopenOnDirty" 'reopen-on-dirty? #t) #f)) #t))
         (forbid-backtrack? (if pol-raw (not (eq? (%review-hash-or-slot pol-raw "forbidBacktracking" 'forbid-backtracking? #t) #f)) #t))
         (req-strong-refut? (if pol-raw (not (eq? (%review-hash-or-slot pol-raw "requireStrongRefutationEvidence" 'require-strong-refutation-evidence? #t) #f)) #t))
         (req-strong-all? (if pol-raw (eq? (%review-hash-or-slot pol-raw "requireStrongEvidenceForAll" 'require-strong-evidence-for-all? #f) #t) #f))
         (exit-target
          (let ((raw (and pol-raw (%review-hash-or-slot pol-raw "exitGateTargetPct" 'exit-gate-target-pct 90))))
            (if (and (exact-integer? raw) (>= raw 1) (<= raw 100)) raw 90)))
         (all-subjects
          (append (map (lambda (e) (sym->str (%review-hash-or-slot e "subject" 'subject ""))) prior-raw)
                  (map (lambda (s) (sym->str (%review-hash-or-slot s "subject" 'subject ""))) state-raw)
                  cand-raw
                  requested-subjects))
         (all-eids (map (lambda (e) (sym->str (%review-hash-or-slot e "entryId" 'entry-id "prior"))) prior-raw))
         (all-digests
          (filter non-empty-string?
                  (append (map (lambda (e) (sym->str (%review-hash-or-slot e "recordedDigest" 'recorded-digest ""))) prior-raw)
                          (map (lambda (s) (sym->str (%review-hash-or-slot s "currentDigest" 'current-digest ""))) state-raw)))))
    (let-values (((subj->i i->subj) (%review-index-strings all-subjects))
                 ((eid->i i->eid) (%review-index-strings all-eids))
                 ((dig->i _i->dig) (%review-index-strings all-digests)))
      (let* ((loc-tbl (make-hash-table))
             (entry-meta (make-hash-table))
             (_fill-loc
              (begin
                (for-each (lambda (e)
                            (let ((s (sym->str (%review-hash-or-slot e "subject" 'subject "")))
                                  (w (%review-hash-or-slot e "locWeight" 'loc-weight 1)))
                              (when (and (non-empty-string? s) (exact-integer? w) (> w 1))
                                (hash-put! loc-tbl s w))))
                          prior-raw)
                (for-each (lambda (s)
                            (let ((subj (sym->str (%review-hash-or-slot s "subject" 'subject "")))
                                  (w (%review-hash-or-slot s "locWeight" 'loc-weight 1)))
                              (when (and (non-empty-string? subj) (exact-integer? w) (> w 0)
                                         (or (> w 1) (not (hash-get loc-tbl subj))))
                                (hash-put! loc-tbl subj w))))
                          state-raw)
                (when (hash-table? loc-raw)
                  (hash-for-each (lambda (k v)
                                   (when (and (string? k) (exact-integer? v) (> v 0))
                                     (hash-put! loc-tbl k v)))
                                 loc-raw))))
             (weight-of (lambda (s) (or (hash-get loc-tbl s) 1)))
             (dig-idx (lambda (d) (if (non-empty-string? d) (hash-ref dig->i d) -1)))
             (prior-rows
              (filter-map
               (lambda (e)
                 (let ((eid (sym->str (%review-hash-or-slot e "entryId" 'entry-id "prior")))
                       (subj (sym->str (%review-hash-or-slot e "subject" 'subject "")))
                       (rdig (sym->str (%review-hash-or-slot e "recordedDigest" 'recorded-digest ""))))
                   (and (non-empty-string? subj)
                        (let-values (((wrong-dir? dir-str evk-str wdig weak-rc)
                                      (%review-entry-weak-code e req-strong-refut? req-strong-all?)))
                          (hash-put! entry-meta (list eid subj) (list dir-str evk-str wdig))
                          (list (hash-ref eid->i eid)
                                (hash-ref subj->i subj)
                                (dig-idx rdig)
                                (if wrong-dir? 1 0)
                                weak-rc)))))
               prior-raw))
             (state-rows
              (filter-map
               (lambda (s)
                 (let ((subj (sym->str (%review-hash-or-slot s "subject" 'subject "")))
                       (cdig (sym->str (%review-hash-or-slot s "currentDigest" 'current-digest "")))
                       (dirty? (eq? (%review-hash-or-slot s "dirty" 'dirty? #f) #t)))
                   (and (non-empty-string? subj)
                        (list (hash-ref subj->i subj) (dig-idx cdig) (if dirty? 1 0)))))
               state-raw))
             (cand-rows (map (lambda (s) (list (hash-ref subj->i s))) (%review-sorted-unique-strings cand-raw)))
             (req-rows (map (lambda (s) (list (hash-ref subj->i s))) (%review-sorted-unique-strings requested-subjects)))
             (eq-dig-rows
              (let loop ((i 0) (n (vector-length _i->dig)) (acc '()))
                (if (>= i n) acc (loop (+ i 1) n (cons (list i i) acc)))))
             (flag-rows
              (append (if skip-covered? '((1)) '())
                      (if reopen-change? '((2)) '())
                      (if reopen-dirty? '((3)) '())
                      (if forbid-backtrack? '((4)) '())))
             (ascent-res
              (gerbil-ascent-evaluate-program
               (relational-program
                (relation prior-entry (eid subj rec-dig dir-code weak-rc) prior-rows)
                (relation subject-state (subj cur-dig dirty-bit) state-rows)
                (relation candidate (subj) cand-rows)
                (relation requested-subject (subj) req-rows)
                (relation equal-digest (d1 d2) eq-dig-rows)
                (relation policy-flag (flag) flag-rows)
                (relation has-state (subj))
                (relation strong-entry (eid subj rec-dig dir-code))
                (relation weak-evidence-entry (eid subj weak-rc))
                (relation stale-entry (eid subj reason-code))
                (relation covered-entry (eid subj))
                (relation wrong-direction-entry (eid subj))
                (relation covered-subject (subj))
                (relation stale-subject (subj))
                (relation backtrack-violation (subj eid))
                (relation unexplored-subject (subj))
                (rule (has-state ?subj) (subject-state ?subj ?cur ?dirty))
                (rule (strong-entry ?eid ?subj ?rec ?dir) (prior-entry ?eid ?subj ?rec ?dir 0))
                (rule (weak-evidence-entry ?eid ?subj 1) (prior-entry ?eid ?subj ?rec ?dir 1))
                (rule (weak-evidence-entry ?eid ?subj 2) (prior-entry ?eid ?subj ?rec ?dir 2))
                (rule (weak-evidence-entry ?eid ?subj 3) (prior-entry ?eid ?subj ?rec ?dir 3))
                (rule (stale-entry ?eid ?subj 1) (strong-entry ?eid ?subj ?rec ?dir) (not (has-state ?subj)))
                (rule (stale-entry ?eid ?subj 2) (policy-flag 3) (strong-entry ?eid ?subj ?rec ?dir) (subject-state ?subj ?cur 1))
                (rule (stale-entry ?eid ?subj 3) (policy-flag 2) (strong-entry ?eid ?subj ?rec ?dir) (subject-state ?subj ?cur ?dirty) (not (equal-digest ?rec ?cur)))
                (rule (covered-entry ?eid ?subj) (policy-flag 1) (strong-entry ?eid ?subj ?rec ?dir) (subject-state ?subj ?cur 0) (equal-digest ?rec ?cur))
                (rule (covered-entry ?eid ?subj) (policy-flag 1) (not (policy-flag 3)) (strong-entry ?eid ?subj ?rec ?dir) (subject-state ?subj ?cur 1) (equal-digest ?rec ?cur))
                (rule (wrong-direction-entry ?eid ?subj) (covered-entry ?eid ?subj) (strong-entry ?eid ?subj ?rec 1))
                (rule (covered-subject ?subj) (covered-entry ?eid ?subj))
                (rule (stale-subject ?subj) (stale-entry ?eid ?subj ?rc))
                (rule (backtrack-violation ?subj ?eid) (policy-flag 4) (requested-subject ?subj) (covered-entry ?eid ?subj) (not (stale-subject ?subj)))
                (rule (unexplored-subject ?subj) (candidate ?subj) (not (covered-subject ?subj)) (not (stale-subject ?subj)))
                (limits 8192 4096 8192))))
             (rows-of (.ref ascent-res 'rows-of))
             (covered-subjects (%review-sorted-unique-strings (map (lambda (r) (vector-ref i->subj (car r))) (rows-of 'covered-subject))))
             (wrong-dir-subjects (%review-sorted-unique-strings (map (lambda (r) (vector-ref i->subj (cadr r))) (rows-of 'wrong-direction-entry))))
             (stale-subjects (%review-sorted-unique-strings (map (lambda (r) (vector-ref i->subj (car r))) (rows-of 'stale-subject))))
             (unexplored-subjects (%review-sorted-unique-strings (map (lambda (r) (vector-ref i->subj (car r))) (rows-of 'unexplored-subject))))
             (weak-entries
              (map (lambda (r)
                     (let* ((eid (vector-ref i->eid (car r)))
                            (subj (vector-ref i->subj (cadr r)))
                            (wrc (caddr r))
                            (reason (cond ((= wrc 1) "weak-prose-only")
                                          ((= wrc 2) "missing-strong-witness-digest")
                                          (else "unrecognized-evidence-kind"))))
                       (.o (entry-id := eid) (subject := subj) (reason := reason))))
                   (rows-of 'weak-evidence-entry)))
             (backtrack-list
              (map (lambda (r)
                     (let* ((subj (vector-ref i->subj (car r)))
                            (eid (vector-ref i->eid (cadr r)))
                            (meta (or (hash-get entry-meta (list eid subj)) '("verified" "" ""))))
                       (.o (subject := subj) (sealed-by := eid) (direction := (car meta)) (witness-digest := (caddr meta)))))
                   (rows-of 'backtrack-violation)))
             (scope-subjects (%review-sorted-unique-strings (if (pair? cand-raw) cand-raw all-subjects)))
             (scope-covered (filter (lambda (s) (and (member s covered-subjects) (not (member s stale-subjects)))) scope-subjects))
             (confirmed-subjects (filter (lambda (s) (not (member s wrong-dir-subjects))) covered-subjects))
             (sum-loc (lambda (xs) (foldl (lambda (s acc) (+ acc (weight-of s))) 0 xs)))
             (total-loc (sum-loc scope-subjects))
             (covered-loc (sum-loc scope-covered))
             (total-cnt (length scope-subjects))
             (cov-cnt (length scope-covered))
             (subj-pct (if (<= total-cnt 0) 100 (quotient (* cov-cnt 100) total-cnt)))
             (loc-pct (if (<= total-loc 0) 100 (quotient (* covered-loc 100) total-loc)))
             (exit-reached?
              (and (> total-cnt 0)
                   (>= loc-pct exit-target)
                   (null? stale-subjects)
                   (null? weak-entries)
                   (null? backtrack-list)))
             (decision
              (cond
               ((pair? backtrack-list) "refused-backtrack")
               ((pair? weak-entries) "refused-weak-evidence")
               (exit-reached? "exit-gate-reached")
               (else "advance-unexplored-frontier"))))
        (.o (schema := "lambda-aitia.coding-review-progress.v1")
            (total-scope-subjects := total-cnt)
            (covered-scope-subjects := cov-cnt)
            (sealed-confirmed-count := (length confirmed-subjects))
            (sealed-wrong-direction-count := (length wrong-dir-subjects))
            (stale-reopened-count := (length stale-subjects))
            (unexplored-count := (length unexplored-subjects))
            (weak-evidence-rejected-count := (length weak-entries))
            (backtrack-violation-count := (length backtrack-list))
            (covered-loc := covered-loc)
            (total-loc := total-loc)
            (subject-coverage-pct := subj-pct)
            (loc-coverage-pct := loc-pct)
            (exit-gate-target-pct := exit-target)
            (exit-gate-reached? := exit-reached?)
            (review-phase-decision := decision)
            (covered-subjects := covered-subjects)
            (wrong-direction-sealed := wrong-dir-subjects)
            (stale-reopened := stale-subjects)
            (unexplored-frontier := unexplored-subjects)
            (weak-evidence-rejected := weak-entries)
            (backtrack-violations := backtrack-list)
            (action-authorized? := #f))))))

;; ── Native Lean-Verified `gerbil-ascent` Finite-Choice Solver ──────────────

(def (solve-review-finite-choice
      ctx-digest (diff-res :~ object?) (ascent-res :~ object?)
      (open-branches :~ list?) (refuted-branches :~ list?) (probes :~ list?)
      (human-approved? : :boolean) (plan-floor-violation? : :boolean)
      (strict-refutation-evidence? #f))
  (let* ((cut-sym (as-sym (if (non-empty-string? ctx-digest)
                            (string-append "cut:" ctx-digest)
                            "cut:live")))
         (diff-bad? (not (.get diff-res passed?)))
         (staged-bad? (> (.get diff-res staged-findings-count) 0))
         (ascent-proven? (and (.get ascent-res admissible?)
                              (equal? (.get ascent-res epistemic-status) "Proven")))
         (strong-probe-refuted
          (filter-map (lambda (p)
                        (and (equal? (opt-slot p 'verdict "") "refutes")
                             (let ((b (opt-slot p 'branch ""))
                                   (k (opt-slot p 'evidence-kind ""))
                                   (d (opt-slot p 'evidence-digest "")))
                               (and (non-empty-string? b)
                                    (or (not strict-refutation-evidence?)
                                        (strong-refutation-evidence? k d))
                                    b))))
                      probes))
         (weak-probe-refuted
          (if (not strict-refutation-evidence?)
            '()
            (filter-map (lambda (p)
                          (and (equal? (opt-slot p 'verdict "") "refutes")
                               (let ((b (opt-slot p 'branch ""))
                                     (k (opt-slot p 'evidence-kind ""))
                                     (d (opt-slot p 'evidence-digest "")))
                                 (and (non-empty-string? b)
                                      (not (strong-refutation-evidence? k d))
                                      (.o (branch := b)
                                          (reason := "wrong-direction-refutation-missing-strong-sha256-evidence")
                                          (detail := (opt-slot p 'detail "")))))))
                        probes)))
         (weak-bare-refuted
          (if (not strict-refutation-evidence?)
            '()
            (filter-map (lambda (b)
                          (and (non-empty-string? b)
                               (not (member b strong-probe-refuted))
                               (.o (branch := b)
                                   (reason := "bare-refuted-branch-without-strong-probe-witness")
                                   (detail := ""))))
                        refuted-branches)))
         (weak-refutations (append weak-probe-refuted weak-bare-refuted))
         (probe-supported
          (filter-map (lambda (p)
                        (and (equal? (opt-slot p 'verdict "") "supports")
                             (let ((b (opt-slot p 'branch "")))
                               (and (non-empty-string? b) b))))
                      probes))
         (all-refuted
          (delete-duplicates/hash
           (if strict-refutation-evidence?
             strong-probe-refuted
             (append refuted-branches strong-probe-refuted))))
         (effective-open
          (cond
           ((pair? open-branches) (delete-duplicates/hash open-branches))
           (ascent-proven? '("verified-unique-world"))
           (diff-bad? '("repair-diff-defects" "attach-guard-probe-witness"))
           (else '("submit-ai-lens-report" "attach-formal-evidence"))))
         (open-rows (map (lambda (b) (list cut-sym (as-sym b))) effective-open))
         (refuted-rows (map (lambda (b) (list cut-sym (as-sym b))) all-refuted))
         (diff-bad-rows (if diff-bad? (list (list cut-sym)) '()))
         (staged-bad-rows (if staged-bad? (list (list cut-sym)) '()))
         (floor-viol-rows (if plan-floor-violation? (list (list cut-sym)) '()))
         (proven-approved-rows
          (if (and ascent-proven? (not diff-bad?) (not staged-bad?) human-approved? (not plan-floor-violation?))
            (list (list cut-sym))
            '()))
         (proven-awaiting-rows
          (if (and ascent-proven? (not diff-bad?) (not staged-bad?) (not human-approved?) (not plan-floor-violation?))
            (list (list cut-sym))
            '()))
         (epistemic-open-rows
          (if (and (not diff-bad?) (not ascent-proven?) (not plan-floor-violation?))
            (list (list cut-sym))
            '()))
         (program
          (relational-choice-program
            (relation open_branch_offer (cut branch) open-rows)
            (relation refuted_branch (cut branch) refuted-rows)
            (relation diff_defect_present (cut) diff-bad-rows)
            (relation staged_defect_present (cut) staged-bad-rows)
            (relation core_floor_violated (cut) floor-viol-rows)
            (relation proven_and_approved (cut) proven-approved-rows)
            (relation proven_awaiting_human (cut) proven-awaiting-rows)
            (relation epistemic_open (cut) epistemic-open-rows)
            (choice review_branch (cut value))
            (choice dispatch_decision (cut value))
            (rule (open (review_branch ?c) ?b)
                  (open_branch_offer ?c ?b))
            (rule (closed (review_branch ?c) ())
                  (review_branch ?c ?b)
                  (refuted_branch ?c ?b))
            (rule (closed (dispatch_decision ?c) ())
                  (core_floor_violated ?c))
            (rule (closed (dispatch_decision ?c) ((value 'repair-mechanical-defects)))
                  (review_branch ?c ?b)
                  (diff_defect_present ?c))
            (rule (closed (dispatch_decision ?c) ((value 'fenced-apply)))
                  (review_branch ?c ?b)
                  (proven_and_approved ?c))
            (rule (closed (dispatch_decision ?c) ())
                  (dispatch_decision ?c (value 'fenced-apply))
                  (staged_defect_present ?c))
            (rule (closed (dispatch_decision ?c) ((value 'human-audit-gate)))
                  (review_branch ?c ?b)
                  (proven_awaiting_human ?c))
            (rule (closed (dispatch_decision ?c) ((value 'epistemic-competition)))
                  (review_branch ?c ?b)
                  (epistemic_open ?c))
            (limits 256 1024 1024)))
         (models (relational-choice-solve program state-budget: 32))
         (worlds
          (let loop ((ms models) (idx 0) (acc '()))
            (if (null? ms)
              (reverse acc)
              (let* ((m (car ms))
                     (b-rows (relational-program-query m 'review_branch))
                     (d-rows (relational-program-query m 'dispatch_decision))
                     (b-prov (relational-program-query m 'review_branch provenance?: #t))
                     (d-prov (relational-program-query m 'dispatch_decision provenance?: #t))
                     (b-val (first-choice-value b-rows))
                     (d-val (first-choice-value d-rows))
                     (b-str (sym->str b-val)))
                (loop (cdr ms)
                      (+ idx 1)
                      (cons (.o (world-index := idx)
                                (review-branch := b-str)
                                (dispatch-decision := (sym->str d-val))
                                (branch-derivation-kind := (sym->str (first-derivation-kind b-prov)))
                                (dispatch-derivation-kind := (sym->str (first-derivation-kind d-prov)))
                                (probe-supported? := (if (member b-str probe-supported) #t #f))
                                (provenance-steps := (+ (length b-prov) (length d-prov)))
                                (action-authorized? := #f))
                            acc))))))
         (wcount (length worlds))
         (status
          (cond
           ((= wcount 0) "unsatisfiable")
           ((= wcount 1) "unique-deduction")
           (else "competing-worlds"))))
    (.o (schema := "lambda-aitia.ascent-finite-choice-solution.v1")
        (choice-status := status)
        (world-count := wcount)
        (worlds := worlds)
        (open-branches-offered := effective-open)
        (refuted-branches := all-refuted)
        (weak-refutations-rejected := weak-refutations)
        (supported-branches := probe-supported)
        (action-authorized? := #f))))

(def +known-review-choices+
  '("discover"
    "validate-plan"
    "repair-diff-defects"
    "attach-guard-probe-witness"
    "compose-subdomain-rule-pack"
    "submit-ai-lens-report"
    "attach-formal-evidence"
    "inspect-causal-detail"
    "inspect-formal-guide"
    "complete-exit-gate-review"
    "request-human-disposition"))

(def +review-plan-dsl-grammar+
  (list
   "(aitia-review-plan <clause>...)  ; Pure datum S-expr (ZERO eval)"
   "  (scenario \"<name>\") (repo \"<path>\") (base-ref \"<git-ref>\") (disclosure \"frontier\"|\"causal\"|\"deep-spec\")"
   "  (open-branches \"<b1>\" \"<b2>\"...) ; Bounded ASCENT open hypotheses"
   "  (refuted-branches \"<b1>\"...) (probes (probe \"<b>\" supports|refutes|inconclusive \"<witness>\")...)"
   "  (depends-on \"<step-a>\" \"<step-b>\") ; Acyclic DAG edge (cycles rejected fail-closed)"
   "  (rule-pack \"<pack-id>\" \"<subdomain>\" (rule \"<id>\" (languages \"rust\" \"scheme\"...) (tokens-all \"<t>\"...) (detail \"...\"))...)"
   "  (formal-model \"<id>\" (mode \"upstream-library-reuse\"|\"ephemeral-ai-overlay\") (library \"@deterministic-engineering/...\") (resolver-digest \"sha256:...\") (countermodel-verified #t) (proof-clean #t) (passed #t))"
   "  (ai-lens-report \"<lens>\" (provider \"<p>\") (model-id \"<m>\") (prompt-digest \"sha256:...\") (engine \"marlin-agent-core\"))"
   "  (check \"<name>\" passed|failed) (required-lenses \"correctness\" \"security\" \"api-regression\" \"nasa-swe146\")"
   "FORBIDDEN (fail-closed, 0 worlds): disable-core-floor, skip-g2, authorize-action, fenced-in-prefix, eval"))

(def (detect-active-languages (changed-paths :~ list?)) => :list
  (let ((langs
         (delete-duplicates/hash
          (filter-map
           (lambda (p)
             (cond
              ((string-suffix? ".rs" p) "rust")
              ((or (string-suffix? ".ss" p) (string-suffix? ".scm" p)) "scheme")
              ((string-suffix? ".py" p) "python")
              ((string-suffix? ".go" p) "go")
              ((or (string-suffix? ".ts" p) (string-suffix? ".tsx" p)) "typescript")
              (else #f)))
           changed-paths))))
    (if (null? langs) '("rust" "scheme") langs)))

(def (render-sexp-plan-template (repo-hint : :string) (base-ref : :string)
                                (target-repo : :string) (changed-paths :~ list?)
                                (recs :~ list?)) => :string
  (let* ((langs (detect-active-languages changed-paths))
         (lang-str (string-join (map (lambda (l) (string-append "\"" l "\"")) langs) " "))
         (top-rec (and (pair? recs) (car recs)))
         (rec-id (if top-rec (.get top-rec model-id) "agent-ifc-capability"))
         (rec-pkg (if top-rec (.get top-rec library-package) "@deterministic-engineering/quint-models")))
    (string-append
     "(aitia-review-plan\n"
     "  (scenario \"" target-repo "-review\")\n"
     "  (repo \"" repo-hint "\")\n"
     "  (base-ref \"" base-ref "\")\n"
     "  (open-branches \"verify-diff-invariants\" \"investigate-boundary-risk\")\n"
     "  (probes\n"
     "    (probe \"verify-diff-invariants\" supports \"describe executable witness\"))\n"
     "  (formal-model \"" rec-id "\"\n"
     "    (mode \"upstream-library-reuse\")\n"
     "    (library \"" rec-pkg "\")\n"
     "    (resolver-digest \"sha256:0000000000000000000000000000000000000000000000000000000000000000\")\n"
     "    (countermodel-verified #t) (proof-clean #t) (passed #t))\n"
     "  (rule-pack \"" target-repo "-subdomain-pack\" \"" target-repo "\"\n"
     "    (rule \"subdomain-invariant-1\"\n"
     "      (languages " lang-str ")\n"
     "      (tokens-all \"forbidden_pattern\")\n"
     "      (detail \"Describe domain-specific invariant\"))))")))

(def (render-quint-overlay-template (recs :~ list?)) => :string
  (let* ((qrec (let loop ((xs recs))
                 (cond
                  ((null? xs) #f)
                  ((equal? (.get (car xs) formal-kind) "quint") (car xs))
                  (else (loop (cdr xs))))))
         (extends-id (if qrec (.get qrec model-id) "agent-ifc-capability")))
    (string-join
     (list (string-append "// @quint-extends " extends-id)
           "// @countermodel step=<buggyStepAction> invariant=safety max-steps=6"
           "// Author a project-specific Quint 0.33 module modeling the target repo's real state variables,"
           "// `val safety: bool = ...`, >=1 positive `run ...Test`, and >=1 `*Countermodel*Test`.")
     "\n")))

(def (render-lean-overlay-template (recs :~ list?)) => :string
  (let* ((lrec (let loop ((xs recs))
                 (cond
                  ((null? xs) #f)
                  ((equal? (.get (car xs) formal-kind) "lean4") (car xs))
                  (else (loop (cdr xs))))))
         (extends-id (if lrec (.get lrec model-id) "SubprocessEnvScrubAndAuthTiming")))
    (string-join
     (list (string-append "-- @lean-extends " extends-id)
           "-- @countermodel"
           "-- Author a project-specific Lean 4 namespace with zero sorry/axiom, >=1 positive theorem,"
           "-- and >=1 `*Countermodel*` refutation theorem verified by `#print axioms`.")
     "\n")))

;; ── Single-Source-of-Truth Tool-Calling JSON Schema Projection ─────────────

(def (gitops-review-tool-schema)
  (.o (schema := "lambda-aitia.model-tool-definition.v1")
      (name := "aitia_review_step")
      (capability := "review")
      (read-only? := #t)
      (action-authorized? := #f)
      (description
       := "Read-only FunFlow/ASCENT SDLC Git/JJ review oracle. Turn 1: call with {} or {repo} to discover live gix/jj-lib diff state, DE G2 findings, recommended DE Quint/Lean models, dslGrammar, repo-tailored (aitia-review-plan ...) sexpPlanTemplate, quintOverlayTemplate, and leanOverlayTemplate. Turn 2+: pass planSexp (zero-eval S-expr) with open-branches, probes (supports/refutes), subdomain rule-pack, and optional quintOverlaySource / leanOverlaySource (executed live by `quint` / `lean` kernel in an isolated sidecar vault with MR05 @countermodel verification) to converge worlds via ASCENT relational-choice-solve. Never executes writes.")))

(def (build-progressive-choices
      (repo-hint : :string) (base-ref : :string) ctx-digest
      (diff-res :~ object?) (ascent-res :~ object?) (fenced-admitted? : :boolean)) => :list
  (let* ((g2-findings (.get diff-res g2-findings))
         (missing-lenses (.get ascent-res missing-lenses))
         (unaddressed (.get ascent-res unaddressed-high-findings))
         (admitted-models (.get ascent-res admitted-formal-models))
         (pending-oracles (.get ascent-res pending-oracles))
         (vacuous-overlays (.get ascent-res vacuous-ephemeral-overlays))
         (open-obs (.get ascent-res open-obligations))
         (first-lens (if (pair? missing-lenses) (car missing-lenses) "security"))
         (choices '()))
    (when (pair? g2-findings)
      (set! choices
            (append choices
                    (list
                     (make-choice-branch
                      choice-id: "repair-diff-defects"
                      effect-class: "verified-epistemic"
                      title: "Repair mechanical G2 or subdomain diff defects without floor weakening"
                      why-open: (string-append (number->string (length g2-findings))
                                               " active diff finding(s) block commit admission")
                      constraints: '("Fix defects in source using C2 replacement directives"
                                     "Do NOT weaken assertions, add skip/ignore, or add silent fallbacks")
                      template: (.o (repo := repo-hint) (base-ref := base-ref) (choice := "discover")))
                     (make-choice-branch
                      choice-id: "attach-guard-probe-witness"
                      effect-class: "verified-epistemic"
                      title: "Submit DE F3 Quint guard-probe witness for disputed defensive checks"
                      why-open: "Competing hypothesis: a flagged check may be an essential boundary invariant"
                      constraints: '("Verdict must come from an executable Quint F3 guard-probe")
                      template: (.o (repo := repo-hint)
                                    (base-ref := base-ref)
                                    (choice := "attach-guard-probe-witness")
                                    (guard-probes := (list (.o (probe-id := "probe-1") (verdict := "essential"))))))))))
    (when (or (pair? missing-lenses) (pair? unaddressed))
      (set! choices
            (append choices
                    (list
                     (make-choice-branch
                      choice-id: "submit-ai-lens-report"
                      effect-class: "verified-epistemic"
                      title: "Submit hypothesized multi-lens AI review report (SWE-146 provenance)"
                      why-open: (if (pair? missing-lenses)
                                  (string-append "Missing required audit lenses: "
                                                 (number->string (length missing-lenses)) " remaining")
                                  "Unaddressed high-severity findings require explicit disposition")
                      constraints: '("epistemicStatus MUST equal \"hypothesized\"; actionAuthorized MUST equal false")
                      template: (.o (repo := repo-hint)
                                    (base-ref := base-ref)
                                    (choice := "submit-ai-lens-report")
                                    (ai-reports
                                     := (list (.o (lens := first-lens)
                                                  (engine-binding := "native-ai-environment")
                                                  (provider := "host-llm")
                                                  (model-id := "replace-with-model-id")
                                                  (prompt-template-digest := "sha256:0000000000000000000000000000000000000000000000000000000000000000")
                                                  (context-digest := ctx-digest)
                                                  (epistemic-status := "hypothesized")
                                                  (findings := '())
                                                  (action-authorized? := #f))))))))))
    (when (or (null? admitted-models) (pair? pending-oracles) (pair? vacuous-overlays))
      (set! choices
            (append choices
                    (list
                     (make-choice-branch
                      choice-id: "attach-formal-evidence"
                      effect-class: "verified-epistemic"
                      title: "Attach DE Quint/Lean formal library reuse or ephemeral @countermodel overlay"
                      why-open: "General case reuses @deterministic-engineering/{quint,lean}-models; special case uses ephemeral-ai-overlay in sidecar vault"
                      constraints: '("Prefer upstream-library-reuse; ephemeral-ai-overlay requires countermodelVerified: true & storedInSidecarVault: true")
                      template: (.o (repo := repo-hint)
                                    (base-ref := base-ref)
                                    (choice := "attach-formal-evidence")
                                    (formal-models
                                     := (list (.o (model-id := "replace-model-id")
                                                  (mode := "upstream-library-reuse")
                                                  (library-package := "@deterministic-engineering/quint-models")
                                                  (resolver-digest := "sha256:0000000000000000000000000000000000000000000000000000000000000000")
                                                  (context-digest := ctx-digest)
                                                  (countermodel-verified? := #t)
                                                  (proof-clean? := #t)
                                                  (passed? := #t)
                                                  (stored-in-sidecar-vault? := #t))))))))))
    (set! choices
          (append choices
                  (list
                   (make-choice-branch
                    choice-id: "compose-subdomain-rule-pack"
                    effect-class: "pure-cas"
                    title: "Attach a subdomain or ephemeral POO RulePack (strictly monotone tightening)"
                    why-open: "Scale governance to any subdomain without modifying Rust; core de-g2-core floor stays immutable"
                    template: (.o (repo := repo-hint)
                                  (base-ref := base-ref)
                                  (choice := "compose-subdomain-rule-pack")
                                  (rule-packs
                                   := (list (.o (pack-id := "my-subdomain-pack")
                                                (subdomain := "my-subdomain")
                                                (source-mode := "ephemeral-ai-proposed")
                                                (rules := (list (.o (rule-id := "subdomain-rule-1")
                                                                    (languages := '("rust" "scheme"))
                                                                    (tokens-all := '("forbidden_token"))
                                                                    (detail := "Describe domain invariant")))))))))
                   (make-choice-branch
                    choice-id: "inspect-causal-detail"
                    effect-class: "pure-cas"
                    title: "Expand full causal trajectory, temporal causality DAG, FunFlow trace, and SARIF"
                    why-open: "Progressive disclosure level 1 (on-demand deep observability)"
                    template: (.o (repo := repo-hint) (base-ref := base-ref) (choice := "inspect-causal-detail") (disclosure := "causal")))
                   (make-choice-branch
                    choice-id: "request-human-disposition"
                    effect-class: "fenced-effect"
                    title: "Present competing hypotheses and verified evidence to human reviewer for disposition"
                    why-open: (if fenced-admitted?
                                "All obligations Proven; ready for human-approved fenced commit"
                                (string-append "Human review required; open obligations: " (number->string (length open-obs))))
                    admitted?: fenced-admitted?
                    constraints: '("AI agents may NEVER self-approve (actionAuthorized: false)")
                    template: (.o (repo := repo-hint) (base-ref := base-ref) (choice := "request-human-disposition")
                                  (conversation-bound? := #t) (human-approved? := #t))))))
    choices))

(def (gitops-review-flow-step (input :~ object?))
  (let* ((ctx-digest (opt-slot input 'context-digest ""))
         (plan-sexp (opt-slot input 'plan-sexp #f))
         (parsed-plan (and (non-empty-string? plan-sexp) (parse-review-plan-sexp plan-sexp ctx-digest)))
         (plan-valid? (or (not parsed-plan) (.get parsed-plan valid?)))
         (plan-floor-violation? (and parsed-plan (.get parsed-plan core-floor-violation?)))
         (repo-hint (or (and parsed-plan (.get parsed-plan repo)) (opt-slot input 'repo ".")))
         (target-repo (opt-slot input 'target-repo "external-repo"))
         (nasa-profile (opt-slot input 'nasa-profile "nasa/sdlc/npr-7150.2d"))
         (base-ref (or (and parsed-plan (.get parsed-plan base-ref)) (opt-slot input 'base-ref "HEAD")))
         (changed-paths (opt-slot input 'changed-paths '()))
         (required-lenses
          (let ((plan-ls (if parsed-plan (.get parsed-plan required-lenses) '()))
                (in-ls (opt-slot input 'required-lenses '())))
            (cond
             ((pair? plan-ls) plan-ls)
             ((pair? in-ls) in-ls)
             (else '("correctness" "security" "api-regression" "nasa-swe146")))))
         (requested-choice (or (opt-slot input 'choice #f)
                               (and parsed-plan "validate-plan")))
         (disclosure
          (let ((raw (or (and parsed-plan (.get parsed-plan disclosure))
                         (opt-slot input 'disclosure "frontier"))))
            (cond
             ((equal? requested-choice "inspect-causal-detail") "causal")
             ((equal? requested-choice "inspect-formal-guide") "deep-spec")
             ((member raw '("frontier" "causal" "deep-spec")) raw)
             (else "frontier"))))
         (choice-valid? (and plan-valid?
                             (or (not requested-choice)
                                 (equal? requested-choice "")
                                 (if (member requested-choice +known-review-choices+) #t #f))))
         (base-de-proj ((.get DeVerificationMonitoring project-monitoring)
                        yuanxu-init-sexp: (opt-slot input 'yuanxu-init-sexp #f)
                        yuanxu-init-source: (opt-slot input 'yuanxu-init-source "init.ss")
                        target-repo: target-repo
                        changed-paths: changed-paths
                        open-edb-signals: (opt-slot input 'open-edb-signals '())))
         (raw-verification-dag (opt-slot input 'verification-dag #f))
         (dag-explicit-mods
          (let ((raw-m (and (hash-table? raw-verification-dag)
                            (hash-get raw-verification-dag "deModules"))))
            (cond
             ((list? raw-m) (filter string? raw-m))
             ((vector? raw-m) (filter string? (vector->list raw-m)))
             (else '()))))
         (nl-query-text
          (string-join
           (filter non-empty-string?
                   (list (opt-slot input 'nl-query "")
                         (if parsed-plan (.get parsed-plan scenario) "")))
           " "))
         (raw-de-subdomains-spec (opt-slot input 'de-subdomains "discover"))
         (session-id (opt-slot input 'session-id ""))
         (sticky-entry (sticky-session-lookup session-id))
         (raw-proj-config-org (opt-slot input 'project-de-config-org #f))
         (raw-proj-config-sexp (opt-slot input 'project-de-config-sexp #f))
         (raw-proj-config-json (opt-slot input 'project-de-config-json #f))
         (raw-proj-config-source (opt-slot input 'project-de-config-source ""))
         (req-de-config-org (opt-slot input 'de-config-org #f))
         (req-de-config-sexp (opt-slot input 'de-config-sexp #f))
         (req-de-config-json (opt-slot input 'de-config-json #f))
         (req-has-de-config?
          (or (non-empty-string? req-de-config-org)
              (non-empty-string? req-de-config-sexp)
              (and req-de-config-json (not (equal? req-de-config-json "")))))
         (sticky-has-de-config?
          (and sticky-entry
               (or (non-empty-string? (hash-get sticky-entry 'cfg-org))
                   (non-empty-string? (hash-get sticky-entry 'cfg-sexp))
                   (hash-get sticky-entry 'cfg-json))))
         (sticky-de-config-carried? (and (not req-has-de-config?) sticky-has-de-config? #t))
         (raw-de-config-org
          (if req-has-de-config? req-de-config-org (and sticky-entry (hash-get sticky-entry 'cfg-org))))
         (raw-de-config-sexp
          (if req-has-de-config? req-de-config-sexp (and sticky-entry (hash-get sticky-entry 'cfg-sexp))))
         (raw-de-config-json
          (if req-has-de-config? req-de-config-json (and sticky-entry (hash-get sticky-entry 'cfg-json))))
         (req-ascent-rules-sexp (opt-slot input 'ascent-rules-sexp #f))
         (req-ascent-rules-org (opt-slot input 'ascent-rules-org #f))
         (req-has-ascent-rules?
          (or (non-empty-string? req-ascent-rules-sexp)
              (non-empty-string? req-ascent-rules-org)))
         (sticky-has-ascent-rules?
          (and sticky-entry
               (or (non-empty-string? (hash-get sticky-entry 'asc-sexp))
                   (non-empty-string? (hash-get sticky-entry 'asc-org)))))
         (sticky-ascent-rules-carried? (and (not req-has-ascent-rules?) sticky-has-ascent-rules? #t))
         (raw-ascent-rules-sexp
          (if req-has-ascent-rules? req-ascent-rules-sexp (and sticky-entry (hash-get sticky-entry 'asc-sexp))))
         (eff-ascent-rules-org
          (if req-has-ascent-rules? req-ascent-rules-org (and sticky-entry (hash-get sticky-entry 'asc-org))))
         (raw-ascent-rules-org
          (let ((parts (filter non-empty-string?
                               (list raw-proj-config-org
                                     raw-de-config-org
                                     eff-ascent-rules-org))))
            (if (pair? parts) (string-join parts "\n") #f)))
         (resolved-de-config
          ((.get DeVerificationMonitoring resolve-de-config-overlay)
           base-config: DeDefaultConfig
           project-config-org: raw-proj-config-org
           project-config-sexp: raw-proj-config-sexp
           project-config-json: raw-proj-config-json
           project-config-source: raw-proj-config-source
           config-org: raw-de-config-org
           config-sexp: raw-de-config-sexp
           config-json: raw-de-config-json
           activate-modules: (delete-duplicates/hash
                              (append dag-explicit-mods (opt-slot input 'activate-modules '())))))
         (de-config-valid? (.ref resolved-de-config 'valid?))
         (de-config-enabled-subs (.ref resolved-de-config 'enabled-subdomains))
         (merged-formal-models-early
          (append (opt-slot input 'formal-models '())
                  (if parsed-plan (.get parsed-plan formal-models) '())))
         (req-evidence-chain (opt-slot input 'evidence-chain #f))
         (effective-evidence-chain
          (or req-evidence-chain (and sticky-entry (hash-get sticky-entry 'evidence-chain))))
         (sticky-prior-ev
          (or (and sticky-entry (hash-get sticky-entry 'observed-ev)) '()))
         (current-observed-overlay-evidence
          (let* ((evs '())
                 (has-qnt-pass?
                  (pair? (filter (lambda (m)
                                   (and (object? m)
                                        (eq? (opt-slot m 'passed? #f) #t)
                                        (not (str-has? (string-downcase (opt-slot m 'model-id "")) ".lean"))))
                                 merged-formal-models-early)))
                 (has-lean-pass?
                  (pair? (filter (lambda (m)
                                   (and (object? m)
                                        (eq? (opt-slot m 'passed? #f) #t)
                                        (or (str-has? (string-downcase (opt-slot m 'model-id "")) ".lean")
                                            (str-has? (string-downcase (opt-slot m 'library-package "")) "lean"))))
                                 merged-formal-models-early)))
                 (has-repro-pass?
                  (pair? (filter (lambda (w)
                                   (and (object? w)
                                        (eq? (opt-slot w 'base-repro-failed? #f) #t)
                                        (eq? (opt-slot w 'patch-repro-passed? #f) #t)))
                                 (opt-slot input 'repro-witnesses '()))))
                 (has-repro-itf-chain?
                  (pair? (filter (lambda (w)
                                   (and (object? w)
                                        (eq? (opt-slot w 'machine-executed? #t) #t)
                                        (eq? (opt-slot w 'base-repro-failed? #f) #t)
                                        (eq? (opt-slot w 'patch-repro-passed? #f) #t)
                                        (let ((dig (opt-slot w 'itf-trace-digest "")))
                                          (and (string? dig)
                                               (string-prefix? "sha256:" dig)
                                               (>= (string-length dig) 71)))))
                                 (opt-slot input 'repro-witnesses '()))))
                 (evs (if (or has-qnt-pass? has-repro-itf-chain?) (cons "ev:quint-itf" evs) evs))
                 (evs (if has-lean-pass? (cons "ev:lean-proof" evs) evs))
                 (evs (if has-repro-pass? (cons "ev:repro-witness" evs) evs))
                 (evs (append (filter-map (lambda (m)
                                            (and (object? m)
                                                 (eq? (opt-slot m 'passed? #f) #t)
                                                 (opt-slot m 'model-id #f)))
                                          merged-formal-models-early)
                              evs)))
            (delete-duplicates/hash evs)))
         (observed-overlay-evidence
          (delete-duplicates/hash (append sticky-prior-ev current-observed-overlay-evidence)))
         (ascent-overlay
          ((.get DeVerificationMonitoring evaluate-ai-ascent-overlay)
           rules-org: raw-ascent-rules-org
           rules-sexp: raw-ascent-rules-sexp
           enabled-subdomains: de-config-enabled-subs
           active-signals: (opt-slot input 'open-edb-signals '())
           observed-evidence: observed-overlay-evidence))
         (ascent-overlay-valid? (and (.ref ascent-overlay 'valid?)
                                     (.ref ascent-overlay 'anti-downgrade-intact?)))
         ;; Persist ONLY newly submitted, machine-validated AI declarations,
         ;; machine-verified formal/repro evidence IDs, and explicit evidenceChain
         ;; into the pure-Scheme per-session sticky store (fail-closed).
         (_sticky-persist
          (sticky-session-update!
           session-id
           (if (and req-has-de-config? de-config-valid?) #t #f)
           req-de-config-org req-de-config-sexp req-de-config-json
           (if (and req-has-ascent-rules? ascent-overlay-valid?) #t #f)
           req-ascent-rules-org req-ascent-rules-sexp
           current-observed-overlay-evidence
           req-evidence-chain))
         (combined-config-subs
          (delete-duplicates/hash
           (append de-config-enabled-subs
                   (.ref ascent-overlay 'tuned-priority-subdomains))))
         (de-subdomains-spec
          (cond
           ((and (pair? combined-config-subs)
                 (or (not (non-empty-string? raw-de-subdomains-spec))
                     (equal? (string-downcase raw-de-subdomains-spec) "discover")))
            (string-join combined-config-subs ","))
           ((pair? combined-config-subs)
            (string-append raw-de-subdomains-spec "," (string-join combined-config-subs ",")))
           (else raw-de-subdomains-spec)))
         (effective-required-lenses
          (delete-duplicates/hash
           (append required-lenses (.ref ascent-overlay 'tuned-lenses))))
         (ai-explicit-mods
          (delete-duplicates/hash
           (append dag-explicit-mods
                   (opt-slot input 'activate-modules '())
                   (.ref resolved-de-config 'enabled-modules))))
         (raw-rule-contract-org (opt-slot input 'de-rule-id-contract-org-text #f))
         (raw-dossier-contract-org (opt-slot input 'de-org-dossier-contract-org-text #f))
         (rule-contract (and (non-empty-string? raw-rule-contract-org)
                             ((.get DeVerificationMonitoring parse-rule-id-contract) raw-rule-contract-org)))
         (dossier-contract (and (non-empty-string? raw-dossier-contract-org)
                                ((.get DeVerificationMonitoring parse-org-dossier-contract) raw-dossier-contract-org)))
         (scan-adp-fn (.get DeVerificationMonitoring scan-repo-sources-adp-metrics))
         (repo-source-samples (opt-slot input 'repo-source-samples '()))
         (de-catalog-org (opt-slot input 'de-catalog-org-text #f))
         ;; STRICT AI-DRIVEN ACTIVATION: DE modules activate ONLY from AI's own
         ;; explicit `deSubdomains`, `activateModules`, `nlQuery`, `verificationDag`,
         ;; or `focusPaths` — NEVER from hardcoded static regexes!
         (de-proj
          (if (non-empty-string? de-catalog-org)
            ((.get DeVerificationMonitoring merge-dynamic-org-projection)
             base-de-proj
             de-catalog-org
             (opt-slot input 'de-library-rev "")
             (opt-slot input 'de-catalog-digest "")
             (opt-slot input 'de-catalog-source "")
             nl-query-text
             changed-paths
             (opt-slot input 'open-edb-signals '())
             ai-explicit-mods
             de-subdomains-spec)
            base-de-proj))
         (active-subdomains (opt-slot de-proj 'enabled-subdomains '()))
         (conc-scanner-enabled? (and (member "concurrency" active-subdomains) #t))
         (stor-scanner-enabled? (and (member "storage-durability" active-subdomains) #t))
         (yuanxu-valid? (.get de-proj yuanxu-valid?))
         (dyn-dag-eval
          (and raw-verification-dag
               ((.get DeVerificationMonitoring evaluate-dynamic-dag) raw-verification-dag)))
         (dyn-dag-admitted? (or (not dyn-dag-eval) (.get dyn-dag-eval admitted?)))
         (merged-rule-packs
          (append (.get de-proj feature-rule-packs)
                  (opt-slot input 'rule-packs '())
                  (if parsed-plan (.get parsed-plan rule-packs) '())))
         (merged-formal-models
          (append (opt-slot input 'formal-models '())
                  (if parsed-plan (.get parsed-plan formal-models) '())))
         (merged-ai-reports
          (append (opt-slot input 'ai-reports '())
                  (if parsed-plan (.get parsed-plan ai-reports) '())))
         (failed-checks (if parsed-plan (.get parsed-plan failed-checks) '()))
         (open-branches
          (delete-duplicates/hash
           (append (opt-slot input 'open-branches '())
                   (if parsed-plan (.get parsed-plan open-branches) '()))))
         (refuted-branches
          (delete-duplicates/hash
           (append (opt-slot input 'refuted-branches '())
                   (if parsed-plan (.get parsed-plan refuted-branches) '()))))
         (probes
          (append (opt-slot input 'probes '())
                  (if parsed-plan (.get parsed-plan probes) '())))
         (staged-only? (and (opt-slot input 'staged-only? #f) #t))
         ;; Shared-prefix (pure-cas) with cross-round FunFlow CAS reuse
         ((values diff-res cas-hit?)
          (cached-diff-defense-audit
           ctx-digest base-ref staged-only?
           (opt-slot input 'staged-diff "")
           (opt-slot input 'unstaged-diff "")
           (opt-slot input 'base-ref-diff "")
           merged-rule-packs
           (opt-slot input 'funflow-receipts '())))
         (ascent-res
          (gitops-sidecar-audit-assess
           (.o (target-repo := target-repo)
               (nasa-profile := nasa-profile)
               (context-digest := ctx-digest)
               (changed-paths := changed-paths)
               (forbidden-prefixes := (let ((p (opt-slot input 'forbidden-prefixes '())))
                                        (if (null? p) '(".agents/aita/" ".aitia/") p)))
               (required-lenses := effective-required-lenses)
               (ai-reports := merged-ai-reports)
               (conversation-bound? := (and (opt-slot input 'conversation-bound? #f) #t))
               (human-approved? := (and (opt-slot input 'human-approved? #f) #t))
               (dispositions := (opt-slot input 'dispositions '()))
               (g2-findings := (.get diff-res g2-findings))
               (guard-probes := (opt-slot input 'guard-probes '()))
               (formal-models := merged-formal-models)
               (repro-witnesses := (opt-slot input 'repro-witnesses '()))
               (pending-oracles := (append (opt-slot input 'pending-oracles '()) failed-checks))
               (coordinator-claimed-admit? := (and (opt-slot input 'coordinator-claimed-admit? #f) #t)))))
         (human-approved? (and (opt-slot input 'human-approved? #f) #t))
         (raw-evidence-chain effective-evidence-chain)
         (focus-paths-in (opt-slot input 'focus-paths '()))
         (progress-review
          (and raw-evidence-chain
               (evaluate-coding-review-progress raw-evidence-chain focus-paths-in)))
         (strict-refut?
          (or (eq? (opt-slot input 'strict-refutation-evidence? #f) #t)
              (and progress-review #t)))
         (backtrack-violations
          (if progress-review (.ref progress-review 'backtrack-violations) '()))
         (weak-chain-entries
          (if progress-review (.ref progress-review 'weak-evidence-rejected) '()))
         (choice-sol
          (solve-review-finite-choice
           ctx-digest diff-res ascent-res open-branches refuted-branches probes human-approved?
           (or plan-floor-violation? (not plan-valid?) (not yuanxu-valid?)
               (not dyn-dag-admitted?) (not de-config-valid?) (not ascent-overlay-valid?)
               (pair? backtrack-violations) (pair? weak-chain-entries))
           strict-refut?))
         (weak-probe-refutations (.ref choice-sol 'weak-refutations-rejected))
         (progress-gate-ok?
          (and (null? backtrack-violations)
               (null? weak-chain-entries)
               (null? weak-probe-refutations)))
         (exit-gate-reached?
          (and progress-review (.ref progress-review 'exit-gate-reached?) (null? weak-probe-refutations) #t))
         (tc (.get diff-res temporal-causality))
         (competing-hyps (.get tc competing-hypotheses))
         (epistemic-status (if (and plan-valid? yuanxu-valid? dyn-dag-admitted?
                                    de-config-valid? ascent-overlay-valid? progress-gate-ok?)
                             (.get ascent-res epistemic-status)
                             "Refuted"))
         (admissible? (and plan-valid? yuanxu-valid? dyn-dag-admitted?
                           de-config-valid? ascent-overlay-valid? progress-gate-ok?
                           (.get ascent-res admissible?)))
         (staged-clean? (= (.get diff-res staged-findings-count) 0))
         (world-count (.get choice-sol world-count))
         (unique-fenced-world?
          (and (= world-count 1)
               (equal? (.get (car (.get choice-sol worlds)) dispatch-decision) "fenced-apply")))
         (fenced-admitted? (and admissible?
                                (equal? epistemic-status "Proven")
                                unique-fenced-world?
                                human-approved?
                                staged-clean?))
         (q-fams (.ref resolved-de-config 'quint-families))
         (raw-recs (.get de-proj recommended-formal-models))
         (filtered-recs
          (if (pair? q-fams)
            (let ((matched
                   (filter (lambda (r)
                             (let ((hay (string-downcase
                                         (string-append (opt-slot r 'module-id "") " "
                                                        (opt-slot r 'quint-model "") " "
                                                        (opt-slot r 'lean-module "")))))
                               (pair? (filter (lambda (fam) (str-has? hay (string-downcase fam)))
                                              q-fams))))
                           raw-recs)))
              (if (pair? matched) matched raw-recs))
            raw-recs))
         (recs (take-at-most
                filtered-recs
                (if (or (.get de-proj explicit-selection?)
                        (not (equal? (opt-slot de-proj 'subdomain-toggle-spec "auto") "auto")))
                  12 10)))
         (cfg-explicit? (not (equal? (.ref resolved-de-config 'source-format) "none")))
         (emit-quint-template? (or (not cfg-explicit?) (.ref resolved-de-config 'quint-enabled?)))
         (emit-lean-template? (or (not cfg-explicit?) (.ref resolved-de-config 'lean-enabled?)))
         ;; Pure-Scheme Progressive Org Formal-Library Mount & Overlay Semantic Gate (Phase 27)
         (all-cat-entries
          (if (non-empty-string? de-catalog-org)
            ((.get DeVerificationMonitoring parse-org-catalog) de-catalog-org)
            '()))
         (enabled-mod-ids (opt-slot de-proj 'enabled-modules '()))
         (dyn-mod-ids (opt-slot de-proj 'de-dynamic-matched-modules '()))
         (activated-cat-entries
          (let* ((matched (filter (lambda (e) (and (member (.ref e 'module-id) enabled-mod-ids) #t))
                                  all-cat-entries))
                 (priority (filter (lambda (e)
                                     (or (and (member (.ref e 'module-id) ai-explicit-mods) #t)
                                         (and (member (.ref e 'module-id) dyn-mod-ids) #t)))
                                   matched))
                 (rest (filter (lambda (e) (not (member e priority))) matched)))
            (append priority rest)))
         (expected-quint-de-mods
          (delete-duplicates/hash
           (filter-map (lambda (e)
                         (let ((p (.ref e 'quint-import-path)))
                           (and (non-empty-string? p) p)))
                       (take-at-most activated-cat-entries 4))))
         (expected-lean-de-mods
          (delete-duplicates/hash
           (filter-map (lambda (e)
                         (let ((m (.ref e 'lean-module)))
                           (and (non-empty-string? m) m)))
                       (take-at-most activated-cat-entries 4))))
         (raw-quint-overlay-src (opt-slot input 'quint-overlay-source #f))
         (raw-lean-overlay-src (opt-slot input 'lean-overlay-source #f))
         (quint-overlay-gate
          (and (non-empty-string? raw-quint-overlay-src)
               ((.get DeVerificationMonitoring evaluate-quint-overlay-semantics)
                raw-quint-overlay-src expected-quint-de-mods)))
         (lean-overlay-gate
          (and (non-empty-string? raw-lean-overlay-src)
               ((.get DeVerificationMonitoring evaluate-lean-overlay-semantics)
                raw-lean-overlay-src expected-lean-de-mods)))
         (quint-overlay-valid? (or (not quint-overlay-gate) (.ref quint-overlay-gate 'valid?)))
         (lean-overlay-valid? (or (not lean-overlay-gate) (.ref lean-overlay-gate 'valid?)))
         (formal-overlay-gate-valid?
          (and quint-overlay-valid? lean-overlay-valid?))
         (quint-discharged?
          (and (member "ev:quint-itf" observed-overlay-evidence)
               quint-overlay-valid?
               #t))
         (lean-discharged?
          (and (member "ev:lean-proof" observed-overlay-evidence)
               lean-overlay-valid?
               #t))
         (is-turn1-discovery?
          (equal? (.ref resolved-de-config 'activation-mode) "ai-on-demand-discovery"))
         (progressive-lib-mount
          ((.get DeVerificationMonitoring project-progressive-library-mount-org)
           (if is-turn1-discovery? '() activated-cat-entries)
           (opt-slot input 'formal-library-sources '())
           quint-enabled?: (and (not is-turn1-discovery?)
                                (or (.ref resolved-de-config 'quint-enabled?)
                                    (and (not cfg-explicit?) (pair? activated-cat-entries))))
           lean-enabled?: (and (not is-turn1-discovery?)
                               (.ref resolved-de-config 'lean-enabled?))
           quint-discharged?: quint-discharged?
           lean-discharged?: lean-discharged?
           force-disclose?: (not formal-overlay-gate-valid?)))
         ;; Token-budgeted progressive self-discovery: emit full Turn-1 teaching kit
         ;; (`dslGrammar`, `sexpPlanTemplate`, `deConfigSchema`, `orgContract`) ONLY on
         ;; true Turn-1 discovery, on choice/plan/yuanxu syntax failure, or on explicit
         ;; `deep-spec`. Partial Stage 2-4 ASCENT/Quint/Lean self-healing carries its
         ;; own targeted `selfHealingHint` and `progressiveLibraryMount` without
         ;; re-dumping ~22 KiB of Turn-1 boilerplate!
         (emit-teaching-kit?
          (or (not choice-valid?)
              (not plan-valid?)
              (not yuanxu-valid?)
              (and is-turn1-discovery?
                   (or (not requested-choice) (equal? requested-choice "discover")))
              (equal? disclosure "deep-spec")))
         (base-choices (build-progressive-choices
                        repo-hint base-ref ctx-digest diff-res ascent-res fenced-admitted?))
         (choices
          (if exit-gate-reached?
            (append base-choices
                    (list
                     (make-choice-branch
                      choice-id: "complete-exit-gate-review"
                      effect-class: "pure-cas"
                      title: "Stop coding review campaign cleanly (finite Exit Gate reached)"
                      why-open: (string-append "LOC coverage reached "
                                               (number->string (.ref progress-review 'loc-coverage-pct))
                                               "% >= exit-gate target "
                                               (number->string (.ref progress-review 'exit-gate-target-pct))
                                               "% with zero stale/weak/backtrack items")
                      admitted?: #t
                      constraints: '("Read-only termination receipt (actionAuthorized: false)")
                      template: (.o (repo := repo-hint) (base-ref := base-ref) (choice := "complete-exit-gate-review")))))
            base-choices))
         (self-healing
          (cond
           ((pair? backtrack-violations)
            (let* ((bt-subjs (map (lambda (v) (.ref v 'subject)) backtrack-violations))
                   (next-unexp (if progress-review (.ref progress-review 'unexplored-frontier) '())))
              (.o (rejected-choice := (or requested-choice "discover"))
                  (message := (string-append
                               "Monotonic Evidence-Chain No-Backtracking Gate refused revisiting already-sealed unchanged subject(s): "
                               (string-join bt-subjs ", ")
                               (if (pair? next-unexp)
                                 (string-append ". Pivot strictly to unexplored frontier: " (string-join (take-at-most next-unexp 5) ", "))
                                 ". No unexplored frontier remains; evaluate Exit Gate.")))
                  (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices)))))
           ((or (pair? weak-chain-entries) (pair? weak-probe-refutations))
            (let* ((weak-ids
                    (append (map (lambda (w) (string-append (.ref w 'subject) "(" (.ref w 'reason) ")")) weak-chain-entries)
                            (map (lambda (w) (string-append (.ref w 'branch) "(" (.ref w 'reason) ")")) weak-probe-refutations))))
              (.o (rejected-choice := (or requested-choice "validate-plan"))
                  (message := (string-append
                               "Wrong-Direction Strong-Evidence Gate rejected prose-only/unbacked refutation(s): "
                               (string-join weak-ids ", ")
                               ". Attach executable differential (O0==O1), compiler-rejection, or Quint/Lean soundness witness with sha256:<64-hex> digest before sealing."))
                  (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices)))))
           ((not formal-overlay-gate-valid?)
            (let* ((hints (filter non-empty-string?
                                  (list (and quint-overlay-gate (not (.ref quint-overlay-gate 'valid?))
                                             (.ref quint-overlay-gate 'org-self-healing-hint))
                                        (and lean-overlay-gate (not (.ref lean-overlay-gate 'valid?))
                                             (.ref lean-overlay-gate 'org-self-healing-hint))))))
              (.o (rejected-choice := (or requested-choice "validate-plan"))
                  (message := (string-append "DE Scheme Formal Overlay Gate refused overlay: "
                                             (string-join hints "\n")))
                  (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices)))))
           ((not ascent-overlay-valid?)
            (.o (rejected-choice := (or requested-choice "discover"))
                (message := (string-append "AI ASCENT overlay refused (Core Floor anti-downgrade): "
                                           (string-join (.ref ascent-overlay 'violations) "; ")))
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           ((not de-config-valid?)
            (.o (rejected-choice := (or requested-choice "discover"))
                (message := (string-append "Invalid declarative DE config (`deConfigSexp`/`deConfigOrg`/`deConfig`): "
                                           (string-join (.ref resolved-de-config 'violations) "; ")))
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           ((not yuanxu-valid?)
            (.o (rejected-choice := (or requested-choice "discover"))
                (message := (or (.get de-proj yuanxu-error) "Invalid Yuanxu `(yuanxu! ...)` declaration"))
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           ((not dyn-dag-admitted?)
            (.o (rejected-choice := (or requested-choice "validate-plan"))
                (message := "Dynamic verification DAG rejected by DE ASCENT MR01-MR08 / AR01-AR05 (inspect dynamicDagEvaluation.mrFindings and arFindings)")
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           ((not plan-valid?)
            (.o (rejected-choice := (or requested-choice "validate-plan"))
                (message := (or (.get parsed-plan error) "Invalid `(aitia-review-plan ...)` S-expression"))
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           ((not choice-valid?)
            (.o (rejected-choice := requested-choice)
                (message := (string-append "Unknown FunFlow review choice `" requested-choice
                                           "`; select one of the admissible choiceIds below."))
                (valid-choice-ids := (map (lambda (c) (.get c choice-id)) choices))))
           (else #f)))
         (plan-validation
          (.o (plan-format := (if parsed-plan "sexp-aitia-review-plan" "json-envelope"))
              (scenario := (if parsed-plan (.get parsed-plan scenario) (string-append target-repo "-live")))
              (validated? := plan-valid?)
              (acyclic? := (if parsed-plan (.get parsed-plan acyclic?) #t))
              (core-floor-intact? := (not plan-floor-violation?))
              (fenced-prefix-forbidden? := #t)
              (zero-eval-datum-parser? := #t)
              (action-authorized? := #f)))
         (shared-prefix
          (.o (effect-class := "pure-cas")
              (fenced-effects-forbidden? := #t)
              (shared-prefix-cas-hit? := cas-hit?)
              (target-repo := target-repo)
              (base-ref := base-ref)
              (context-digest := ctx-digest)
              (changed-files-count := (length changed-paths))
              (diff-decision := (.get diff-res decision))
              (total-diff-findings := (.get diff-res total-findings))
              (staged-findings-count := (.get diff-res staged-findings-count))
              (unstaged-findings-count := (.get diff-res unstaged-findings-count))
              (base-ref-findings-count := (.get diff-res base-ref-findings-count))
              (rule-packs-applied := (.get diff-res rule-packs-applied))
              (core-floor-preserved? := (.get diff-res core-floor-preserved?))
              (funflow-receipts-count := (.get diff-res funflow-receipts-count))))
         (eng-metrics
          (scan-adp-fn
           repo-source-samples
           changed-paths
           (opt-slot input 'de-library-rev "")
           (opt-slot input 'de-catalog-digest "")
           (opt-slot de-proj 'de-catalog-entry-count 0)
           (length (opt-slot de-proj 'de-dynamic-matched-modules '()))
           (length (filter (lambda (m) (and (object? m) (eq? (opt-slot m 'passed? #f) #t)))
                           merged-formal-models))
           (length (.get ascent-res confirmed-repro-witnesses))
           (.get diff-res total-findings)
           conc-scanner-enabled?
           (opt-slot de-proj 'subdomain-toggle-spec de-subdomains-spec)
           (opt-slot de-proj 'enabled-subdomains '())
           (opt-slot de-proj 'disabled-subdomains '())
           stor-scanner-enabled?
           rule-contract
           strip-code-only))
         (org-dossier-draft (opt-slot input 'org-dossier-draft #f))
         (org-dossier-validation
          (and (non-empty-string? org-dossier-draft)
               ((.get DeVerificationMonitoring validate-org-dossier-draft)
                org-dossier-draft rule-contract dossier-contract)))
         (org-contract-proj
          (and (or rule-contract dossier-contract)
               (or emit-teaching-kit?
                   (and org-dossier-validation (not (.ref org-dossier-validation 'valid?))))
               ((.get DeVerificationMonitoring project-llm-org-contract)
                rule-contract dossier-contract
                (opt-slot de-proj 'enabled-subdomains '()))))
         (de-config-schema-proj
          (and (or emit-teaching-kit? (not de-config-valid?))
               ((.get DeVerificationMonitoring project-de-config-schema) DeDefaultConfig)))
         (enforced-formal-obs
          (let* ((obs '())
                 (obs (if (and (.ref resolved-de-config 'quint-enabled?) (not quint-discharged?))
                        (cons (string-append "de-config:quint-required:" (.ref resolved-de-config 'quint-bound)) obs)
                        obs))
                 (obs (if (and (.ref resolved-de-config 'lean-enabled?) (not lean-discharged?))
                        (cons "de-config:lean-required:zero-sorry" obs)
                        obs)))
            obs))
         (merged-open-obligations
          (delete-duplicates/hash
           (append (.get ascent-res open-obligations)
                   (.ref ascent-overlay 'open-obligations)
                   enforced-formal-obs)))
         (merged-supported-obligations
          (delete-duplicates/hash
           (append (.get ascent-res supported-obligations)
                   (.ref ascent-overlay 'discharged-obligations))))
         (merged-blockers
          (let* ((b (.get ascent-res blockers))
                 (b (if (null? backtrack-violations) b (cons "evidence-chain-backtrack-forbidden" b)))
                 (b (if (and (null? weak-chain-entries) (null? weak-probe-refutations)) b
                        (cons "wrong-direction-lacks-strong-evidence" b)))
                 (b (if plan-valid? b (cons "invalid-declarative-review-plan" b)))
                 (b (if yuanxu-valid? b (cons "invalid-yuanxu-declaration" b)))
                 (b (if de-config-valid? b (cons "invalid-declarative-de-config" b)))
                 (b (if (.ref ascent-overlay 'anti-downgrade-intact?) b
                        (cons "ascent-overlay-anti-downgrade-refused" b)))
                 (b (if (.ref ascent-overlay 'valid?) b
                        (cons "invalid-ascent-overlay" b)))
                 (b (if formal-overlay-gate-valid? b
                        (cons "formal-overlay-semantic-gate-refused" b)))
                 (b (if dyn-dag-admitted? b (cons "dynamic-verification-dag-refused" b))))
            (delete-duplicates/hash b))))
    (.o (:: @ FunflowReviewFrontier.)
        (choice-accepted? := (and choice-valid? yuanxu-valid? dyn-dag-admitted?
                                  de-config-valid? ascent-overlay-valid? formal-overlay-gate-valid?
                                  progress-gate-ok?))
        (requested-choice := (or requested-choice "discover"))
        (disclosure-level := disclosure)
        (emit-teaching-kit? := emit-teaching-kit?)
        (shared-prefix := shared-prefix)
        (progress-review := progress-review)
        (weak-refutations-rejected := weak-probe-refutations)
        (de-monitoring-projection := de-proj)
        (de-config-resolution := resolved-de-config)
        (de-config-quint-discharged? := quint-discharged?)
        (de-config-lean-discharged? := lean-discharged?)
        (de-config-schema := de-config-schema-proj)
        (ascent-overlay-evaluation := ascent-overlay)
        (progressive-library-mount := progressive-lib-mount)
        (quint-overlay-semantic-gate := quint-overlay-gate)
        (lean-overlay-semantic-gate := lean-overlay-gate)
        (sticky-session-id := session-id)
        (sticky-de-config-carried? := sticky-de-config-carried?)
        (sticky-ascent-rules-carried? := sticky-ascent-rules-carried?)
        (engineering-metrics := eng-metrics)
        (org-contract := org-contract-proj)
        (org-dossier-validation := org-dossier-validation)
        (dynamic-dag-evaluation := dyn-dag-eval)
        (epistemic-status := (if formal-overlay-gate-valid? epistemic-status "Refuted"))
        (world-count := world-count)
        (admissible? := (and choice-valid? admissible? formal-overlay-gate-valid?))
        (fenced-tail-admitted? := fenced-admitted?)
        (open-obligations := merged-open-obligations)
        (supported-obligations := merged-supported-obligations)
        (blockers := merged-blockers)
        (competing-hypotheses := competing-hyps)
        (ascent-choice-solution := choice-sol)
        (plan-validation := plan-validation)
        (recommended-formal-models := recs)
        (confirmed-repro-witnesses := (.get ascent-res confirmed-repro-witnesses))
        (unconfirmed-repro-witnesses := (.get ascent-res unconfirmed-repro-witnesses))
        (failed-repro-patches := (.get ascent-res failed-repro-patches))
        (g2-dirty-repro-patches := (.get ascent-res g2-dirty-repro-patches))
        (dsl-grammar := (if emit-teaching-kit? +review-plan-dsl-grammar+ #f))
        (sexp-plan-template := (if emit-teaching-kit?
                                 (render-sexp-plan-template repo-hint base-ref target-repo changed-paths recs)
                                 #f))
        (quint-overlay-template := (if (and emit-teaching-kit? emit-quint-template?)
                                     (render-quint-overlay-template recs)
                                     #f))
        (lean-overlay-template := (if (and emit-teaching-kit? emit-lean-template?)
                                    (render-lean-overlay-template recs)
                                    #f))
        (choices := choices)
        (self-healing-hint := self-healing)
        (diff-result := diff-res)
        (ascent-result := ascent-res)
        (action-authorized? := #f))))
