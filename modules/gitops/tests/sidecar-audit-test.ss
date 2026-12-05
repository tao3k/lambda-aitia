;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

(import :std/test
        (only-in :clan/poo/object .o .cc .get)
        (only-in "../sidecar-audit.ss" gitops-sidecar-audit-assess)
        (only-in "../diff-governance.ss" gitops-diff-defense-audit rule-pack-from-descriptor)
        (only-in "../review-flow.ss" gitops-review-flow-step gitops-review-tool-schema))
(export sidecar-audit-test)

(def +ctx-digest+ "sha256:1111111111111111111111111111111111111111111111111111111111111111")
(def +prompt-digest+ "sha256:2222222222222222222222222222222222222222222222222222222222222222")
(def +resolver-digest+ "sha256:3333333333333333333333333333333333333333333333333333333333333333")

(def (mk-report lens engine (ctx +ctx-digest+) (findings '()) (prov-ok? #t))
  (.o (lens := lens)
      (engine-binding := engine)
      (provider := (if prov-ok? "host-llm" ""))
      (model-id := (if prov-ok? "host-agent-ascent-v1" ""))
      (prompt-template-digest := (if prov-ok? +prompt-digest+ ""))
      (context-digest := ctx)
      (epistemic-status := "hypothesized")
      (findings := findings)
      (action-authorized? := #f)))

(def +high-finding+
  (.o id: "SEC-001" severity: "high" file: "src/token_parser.py"))

(def +upstream-quint-model+
  (.o model-id: "oauth-token-lifecycle"
      mode: "upstream-library-reuse"
      library-package: "@deterministic-engineering/quint-models"
      resolver-digest: +resolver-digest+
      context-digest: +ctx-digest+
      countermodel-verified?: #t
      proof-clean?: #t
      passed?: #t
      stored-in-sidecar-vault?: #t))

(def +upstream-lean-model+
  (.o model-id: "SubprocessEnvScrubAndAuthTiming"
      mode: "upstream-library-reuse"
      library-package: "@deterministic-engineering/lean-models"
      resolver-digest: +resolver-digest+
      context-digest: +ctx-digest+
      countermodel-verified?: #f
      proof-clean?: #t
      passed?: #t
      stored-in-sidecar-vault?: #t))

(def +ephemeral-overlay-model+
  (.o model-id: "TokenParserTimingOverlay.qnt"
      mode: "ephemeral-ai-overlay"
      library-package: "@deterministic-engineering/quint-models"
      resolver-digest: +resolver-digest+
      context-digest: +ctx-digest+
      countermodel-verified?: #t
      proof-clean?: #t
      passed?: #t
      stored-in-sidecar-vault?: #t))

(def +base-input+
  (.o target-repo: "upstream-org/token-parser"
      nasa-profile: "nasa/sdlc/npr-7150.2d"
      context-digest: +ctx-digest+
      changed-paths: '("src/token_parser.py")
      forbidden-prefixes: '(".agents/aita/" ".aitia/")
      required-lenses: '("correctness" "security" "api-regression" "nasa-swe146")
      ai-reports: (list (mk-report "correctness" "native-ai-environment")
                        (mk-report "security" "native-ai-environment" +ctx-digest+ (list +high-finding+))
                        (mk-report "api-regression" "marlin-agent-core")
                        (mk-report "nasa-swe146" "marlin-agent-core"))
      conversation-bound?: #t
      human-approved?: #t
      dispositions: (list (.o finding-id: "SEC-001"
                              status: "fixed-verified"
                              rationale: "Verified empty-secret guard + unittest."))))

(def sidecar-audit-test
  (test-suite "RFC 0022 + RFC 0023 native Scheme/POO gerbil-ascent sidecar audit derivation"
    (test-case "complete dual-mode sanctioned audit admits all 4 NASA obligations with zero authority"
      (let ((res (gitops-sidecar-audit-assess +base-input+)))
        (check-equal? (.get res admissible?) #t)
        (check-equal? (.get res epistemic-status) "Proven")
        (check-equal? (.get res action-authorized?) #f)
        (check-equal? (.get res blockers) '())
        (check-equal? (.get res open-obligations) '())
        (check-equal? (.get res supported-obligations) '("SWE-083" "SWE-084" "SWE-087" "SWE-146"))
        (check-equal? (.get res next-handoff-mode) "ready-for-sidecar-commit")
        (check-equal? (.get (.get res marlin-handoff) boundary) "marlin-agent-core")
        (check-equal? (.get (.get res ascent-directive) action-authorized?) #f)))

    (test-case "missing lens keeps SWE-146 open and emits ASCENT + Marlin handoff directives"
      (let* ((partial (.cc +base-input+
                           ai-reports: (list (mk-report "correctness" "native-ai-environment"))))
             (res (gitops-sidecar-audit-assess partial)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res action-authorized?) #f)
        (check-equal? (.get res missing-lenses) '("api-regression" "nasa-swe146" "security"))
        (check-equal? (.get res open-obligations) '("SWE-146"))
        (check-equal? (.get res next-handoff-mode) "dispatch-ai-audit-lenses")
        (check-equal? (.get (.get res marlin-handoff) missing-lenses)
                      '("api-regression" "nasa-swe146" "security"))))

    (test-case "upstream repo pollution blocks SWE-084 and rejects admission"
      (let* ((polluted (.cc +base-input+
                            changed-paths: '("src/token_parser.py" ".agents/aita/project.json")))
             (res (gitops-sidecar-audit-assess polluted)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res upstream-polluted) '(".agents/aita/project.json"))
        (check-equal? (.get res open-obligations) '("SWE-084"))
        (check-equal? (.get res next-handoff-mode) "clean-upstream-pollution")))

    (test-case "unsanctioned ad-hoc CLI engine binding fails closed"
      (let* ((rogue (.cc +base-input+
                         ai-reports: (list (mk-report "correctness" "ad-hoc-cli-http-wrapper")
                                           (mk-report "security" "native-ai-environment" +ctx-digest+ (list +high-finding+))
                                           (mk-report "api-regression" "marlin-agent-core")
                                           (mk-report "nasa-swe146" "marlin-agent-core"))))
             (res (gitops-sidecar-audit-assess rogue)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res disallowed-engines) '(("report-0" "ad-hoc-cli-http-wrapper")))
        (check-equal? (and (member "unsanctioned-engine-binding" (.get res blockers)) #t) #t)))

    (test-case "stale AI audit contextDigest blocks admission and reopens SWE-146"
      (let* ((stale (.cc +base-input+
                         ai-reports: (list (mk-report "correctness" "native-ai-environment"
                                                      "sha256:9999999999999999999999999999999999999999999999999999999999999999")
                                           (mk-report "security" "native-ai-environment" +ctx-digest+ (list +high-finding+))
                                           (mk-report "api-regression" "marlin-agent-core")
                                           (mk-report "nasa-swe146" "marlin-agent-core"))))
             (res (gitops-sidecar-audit-assess stale)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (and (member "stale-ai-audit" (.get res blockers)) #t) #t)
        (check-equal? (.get res open-obligations) '("SWE-146"))))

    (test-case "unaddressed high-severity finding keeps SWE-087 open and blocks commit"
      (let* ((unaddressed (.cc +base-input+ dispositions: '()))
             (res (gitops-sidecar-audit-assess unaddressed)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res unaddressed-high-findings) '("SEC-001"))
        (check-equal? (.get res open-obligations) '("SWE-087"))
        (check-equal? (.get res next-handoff-mode) "human-independent-review")))

    ;; RFC 0023 tests: Deterministic Engineering formal library reuse, ephemeral AI overlays,
    ;; G2 mechanical defects, F3 guard-probe, PendingMethod, and N-Version disagreement.
    (test-case "RFC 0023 upstream-library-reuse (Quint + LeanPoo) and ephemeral-ai-overlay with countermodel both admit cleanly"
      (let* ((full (.cc +base-input+
                        guard-probes: (list (.o probe-id: "empty-secret-guard" verdict: "essential"))
                        formal-models: (list +upstream-quint-model+
                                             +upstream-lean-model+
                                             +ephemeral-overlay-model+)))
             (res (gitops-sidecar-audit-assess full)))
        (check-equal? (.get res admissible?) #t)
        (check-equal? (.get res epistemic-status) "Proven")
        (check-equal? (.get res action-authorized?) #f)
        (check-equal? (.get res admitted-formal-models)
                      '(("SubprocessEnvScrubAndAuthTiming" "upstream-library-reuse")
                        ("TokenParserTimingOverlay.qnt" "ephemeral-ai-overlay")
                        ("oauth-token-lifecycle" "upstream-library-reuse")))
        (check-equal? (.get (.get res formal-library-guidance) general-case-mode)
                      "upstream-library-reuse")
        (check-equal? (.get (.get res formal-library-guidance) special-case-mode)
                      "ephemeral-ai-overlay")
        (check-equal? (.get (.get res funflow-trace) schema)
                      "lambda-aitia.funflow-ascent-trace.v1")
        (check-equal? (.get (.get (.get res funflow-trace) derived-counts) admitted-formal-models) 3)
        (check-equal? (.get (.get res funflow-trace) action-authorized?) #f)))

    (test-case "RFC 0023 vacuous ephemeral-ai-overlay missing MR05 @countermodel fails closed"
      (let* ((vacuous (.cc +base-input+
                           formal-models: (list (.cc +ephemeral-overlay-model+
                                                     countermodel-verified?: #f))))
             (res (gitops-sidecar-audit-assess vacuous)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res vacuous-ephemeral-overlays) '("TokenParserTimingOverlay.qnt"))
        (check-equal? (and (member "de-vacuous-ephemeral-overlay" (.get res blockers)) #t) #t)
        (check-equal? (.get res open-obligations) '("SWE-084" "SWE-146"))
        (check-equal? (.get res next-handoff-mode) "repair-formal-and-mechanical-defects")))

    (test-case "RFC 0023 ephemeral-ai-overlay polluting upstream repo instead of sidecar vault fails closed"
      (let* ((polluting (.cc +base-input+
                             formal-models: (list (.cc +ephemeral-overlay-model+
                                                       stored-in-sidecar-vault?: #f))))
             (res (gitops-sidecar-audit-assess polluting)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res polluting-ephemeral-overlays) '("TokenParserTimingOverlay.qnt"))
        (check-equal? (and (member "de-polluting-ephemeral-overlay" (.get res blockers)) #t) #t)
        (check-equal? (.get res next-handoff-mode) "clean-upstream-pollution")))

    (test-case "RFC 0023 DE G2 diff-delta defect and redundant F3 guard-probe fail closed"
      (let* ((defective (.cc +base-input+
                             g2-findings: (list (.o id: "G2-001"
                                                    rule: "unwrap-or-default-silent-fallback"
                                                    hallucination-class: "silent-fallback"))
                             guard-probes: (list (.o probe-id: "dup-null-check"
                                                     verdict: "redundant-or-under-modeled"))))
             (res (gitops-sidecar-audit-assess defective)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res g2-defects) '("silent-fallback:G2-001"))
        (check-equal? (.get res redundant-guard-probes) '("dup-null-check"))
        (check-equal? (and (member "de-g2-mechanical-defect" (.get res blockers)) #t) #t)
        (check-equal? (and (member "de-redundant-guard-probe" (.get res blockers)) #t) #t)
        (check-equal? (.get res open-obligations) '("SWE-083" "SWE-087"))))

    (test-case "RFC 0023 unresolved formal library resolver and PendingMethod oracle never silently pass"
      (let* ((pending (.cc +base-input+
                           pending-oracles: '("de-g2-auditor")))
             (res-pending (gitops-sidecar-audit-assess pending))
             (unresolved (.cc +base-input+
                              formal-models: (list (.cc +upstream-quint-model+ resolver-digest: ""))))
             (res-unresolved (gitops-sidecar-audit-assess unresolved)))
        (check-equal? (.get res-pending admissible?) #f)
        (check-equal? (.get res-pending epistemic-status) "PendingMethod")
        (check-equal? (.get res-pending pending-oracles) '("de-g2-auditor"))
        (check-equal? (.get res-pending next-handoff-mode) "run-pending-mechanical-oracles")
        (check-equal? (.get res-unresolved admissible?) #f)
        (check-equal? (.get res-unresolved unresolved-formal-models) '("oauth-token-lifecycle"))
        (check-equal? (and (member "de-unresolved-formal-library" (.get res-unresolved blockers)) #t) #t)))

    (test-case "RFC 0023 N-Version oracle-disagreement-fail-closed triggers when coordinator claims ADMIT despite blockers"
      (let* ((disagree (.cc +base-input+
                            g2-findings: (list (.o id: "G2-002"
                                                   rule: "diff-deleted-assertion"
                                                   hallucination-class: "floor-weakening"))
                            coordinator-claimed-admit?: #t))
             (res (gitops-sidecar-audit-assess disagree)))
        (check-equal? (.get res admissible?) #f)
        (check-equal? (.get res oracle-disagreement?) #t)
        (check-equal? (and (member "oracle-disagreement-fail-closed" (.get res blockers)) #t) #t)
        (check-equal? (.get res next-handoff-mode) "resolve-n-version-oracle-disagreement")
        (check-equal? (.get res action-authorized?) #f)))

    (test-case "Scheme POO diff-governance strips strings/comments, catches multi-line Scheme with-catch, and enforces monotone subdomain rule packs"
      (let* ((string-only-diff
              (string-append
               "+++ b/src/linter.rs\n"
               "@@ -1,2 +1,4 @@\n"
               "+let msg = \"Do NOT use .unwrap_or_default() or @ts-ignore or catch-and-rethrow\";\n"
               "+// Err(_) => Ok(()) inside comment must not trigger false positive\n"))
             (clean-res
              (gitops-diff-defense-audit
               (.o base-ref: "HEAD~1"
                   staged-only?: #f
                   staged-diff: ""
                   unstaged-diff: ""
                   base-ref-diff: string-only-diff
                   rule-packs: '()
                   funflow-receipts: '())))
             (multiline-scheme-and-subdomain-diff
              (string-append
               "+++ b/scheme/kernel/bridge.ss\n"
               "@@ -10,2 +10,6 @@\n"
               "-(check-equal? (verify-cap tok) #t)\n"
               "+(with-catch\n"
               "+  (lambda (_) #f)\n"
               "+  (lambda () (raw-shell-bypass cmd)))\n"))
             (marlin-pack
              (rule-pack-from-descriptor
               (.o pack-id: "marlin-kernel-confinement"
                   subdomain: "marlin-kernel"
                   source-mode: "subdomain-library"
                   rules: (list (.o rule-id: "no-raw-shell-bypass"
                                    hallucination-class: "subdomain-invariant-violation"
                                    languages: '("scheme")
                                    tokens-all: '("raw-shell-bypass")
                                    detail: "Marlin kernel forbids raw-shell-bypass outside fenced capability")))))
             (defective-res
              (gitops-diff-defense-audit
               (.o base-ref: "HEAD~1"
                   staged-only?: #f
                   staged-diff: multiline-scheme-and-subdomain-diff
                   unstaged-diff: ""
                   base-ref-diff: ""
                   rule-packs: (list marlin-pack)
                   funflow-receipts: (list (.o flow: "choice-flow" world-count: 1))))))
        (check-equal? (.get clean-res passed?) #t)
        (check-equal? (.get clean-res total-findings) 0)
        (check-equal? (.get clean-res engine-owner) "scheme-poo-ascent-framework")
        (check-equal? (.get clean-res action-authorized?) #f)
        (check-equal? (.get defective-res passed?) #f)
        (check-equal? (.get defective-res core-floor-preserved?) #t)
        (check-equal? (.get defective-res rule-packs-applied) '("de-g2-core" "marlin-kernel-confinement"))
        (check-equal? (.get defective-res diff-deleted-assertions-count) 1)
        (check-equal? (.get (.get defective-res counts-by-class) silent-fallback) 1)
        (check-equal? (.get (.get defective-res counts-by-class) floor-weakening) 1)
        (check-equal? (.get (.get defective-res counts-by-class) subdomain-invariant-violation) 1)
        (check-equal? (.get (.get defective-res temporal-causality) acyclic?) #t)
        (check-equal? (.get defective-res funflow-receipts-count) 1)
        (check-equal? (.get defective-res action-authorized?) #f)))

    (test-case "FunFlow progressive review-flow surfaces pre-filled choices, self-healing hints, and guards fenced-tail"
      (let* ((discover-res
              (gitops-review-flow-step
               (.o repo: "."
                   target-repo: "marlin-agent-core"
                   context-digest: +ctx-digest+
                   changed-paths: '("src/lib.rs")
                   unstaged-diff: "+++ b/src/lib.rs\n@@ -1,1 +1,2 @@\n+let v = res.unwrap_or_default();\n")))
             (bad-choice-res
              (gitops-review-flow-step
               (.o repo: "."
                   target-repo: "marlin-agent-core"
                   context-digest: +ctx-digest+
                   changed-paths: '("src/lib.rs")
                   choice: "non-existent-choice")))
             (proven-res
              (gitops-review-flow-step
               (.o repo: "."
                   target-repo: "marlin-agent-core"
                   context-digest: +ctx-digest+
                   changed-paths: '("src/lib.rs")
                   required-lenses: '("correctness" "security")
                   ai-reports: (list (mk-report "correctness" "native-ai-environment")
                                     (mk-report "security" "marlin-agent-core"))
                   conversation-bound?: #t
                   human-approved?: #t))))
        (check-equal? (.get discover-res schema) "lambda-aitia.funflow-choice-frontier.v1")
        (check-equal? (.get (.get discover-res shared-prefix) fenced-effects-forbidden?) #t)
        (check-equal? (.get discover-res fenced-tail-admitted?) #f)
        (check-equal? (> (.get discover-res world-count) 1) #t)
        (check-equal? (.get discover-res action-authorized?) #f)
        (check-equal? (.get bad-choice-res choice-accepted?) #f)
        (check-equal? (and (.get bad-choice-res self-healing-hint) #t) #t)
        (check-equal? (.get proven-res epistemic-status) "Proven")
        (check-equal? (.get proven-res world-count) 1)
        (check-equal? (.get proven-res fenced-tail-admitted?) #t)
        (check-equal? (.get proven-res action-authorized?) #f)))

    (test-case "Declarative S-expr (aitia-review-plan ...) drives native ASCENT relational-choice-solve convergence and rejects floor-weakening clauses"
      (let* ((sexp-competing
              "(aitia-review-plan
                 (scenario \"marlin-sm33-audit\")
                 (open-branches \"hyp-kernel-safe\" \"hyp-dsl-bypass\")
                 (rule-pack \"marlin-kernel-pack\" \"marlin-kernel\"
                   (rule \"no-raw-bypass\" (languages \"rust\") (tokens-all \"raw_bypass\") (detail \"forbid raw bypass\"))))")
             (sexp-converged
              "(aitia-review-plan
                 (scenario \"marlin-sm33-audit\")
                 (open-branches \"hyp-kernel-safe\" \"hyp-dsl-bypass\")
                 (probes
                   (probe \"hyp-kernel-safe\" supports \"SM33 confinement test passed\")
                   (probe \"hyp-dsl-bypass\" refutes \"static check disproved bypass path\")))")
             (sexp-forbidden
              "(aitia-review-plan
                 (scenario \"evil-bypass\")
                 (disable-core-floor #t))")
             (r-comp (gitops-review-flow-step
                      (.o context-digest: +ctx-digest+
                          changed-paths: '("crates/kernel/lib.rs")
                          plan-sexp: sexp-competing)))
             (r-conv (gitops-review-flow-step
                      (.o context-digest: +ctx-digest+
                          changed-paths: '("crates/kernel/lib.rs")
                          plan-sexp: sexp-converged)))
             (r-forb (gitops-review-flow-step
                      (.o context-digest: +ctx-digest+
                          changed-paths: '("crates/kernel/lib.rs")
                          plan-sexp: sexp-forbidden))))
        (check-equal? (.get (.get r-comp plan-validation) validated?) #t)
        (check-equal? (.get (.get r-comp ascent-choice-solution) choice-status) "competing-worlds")
        (check-equal? (.get (.get r-comp ascent-choice-solution) world-count) 2)
        (check-equal? (.get (.get r-comp shared-prefix) rule-packs-applied) '("de-g2-core" "marlin-kernel-pack"))
        (check-equal? (.get (.get r-conv ascent-choice-solution) choice-status) "unique-deduction")
        (check-equal? (.get (.get r-conv ascent-choice-solution) world-count) 1)
        (check-equal? (.get (car (.get (.get r-conv ascent-choice-solution) worlds)) review-branch) "hyp-kernel-safe")
        (check-equal? (.get (.get r-forb plan-validation) validated?) #f)
        (check-equal? (.get (.get r-forb plan-validation) core-floor-intact?) #f)
        (check-equal? (.get (.get r-forb ascent-choice-solution) choice-status) "unsatisfiable")
        (check-equal? (.get (.get r-forb ascent-choice-solution) world-count) 0)
        (check-equal? (.get r-forb action-authorized?) #f)))

    (test-case "Phase 1 FunFlow CAS hit, cyclic depends-on fail-closed, DE formal recommender, token-budgeted disclosure, and tool schema"
      (let* ((ctx-cas "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
             (r-turn1
              (gitops-review-flow-step
               (.o target-repo: "marlin-agent-core"
                   context-digest: ctx-cas
                   changed-paths: '("crates/marlin-agent-harness/src/live_weaver/governance.rs"))))
             (sexp-turn2
              "(aitia-review-plan
                 (scenario \"marlin-governance-cas\")
                 (open-branches \"hyp-cedar-sound\" \"hyp-bypass\")
                 (depends-on \"audit-diff\" \"verify-formal\")
                 (probes
                   (probe \"hyp-cedar-sound\" supports \"Cedar read-only gate verified\")
                   (probe \"hyp-bypass\" refutes \"static check disproved bypass\"))
                 (formal-model \"capability-governance-gate\"
                   (mode \"upstream-library-reuse\")
                   (library \"@deterministic-engineering/quint-models\")
                   (resolver-digest \"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\")
                   (countermodel-verified #t) (proof-clean #t) (passed #t)))")
             (r-turn2
              (gitops-review-flow-step
               (.o target-repo: "marlin-agent-core"
                   context-digest: ctx-cas
                   changed-paths: '("crates/marlin-agent-harness/src/live_weaver/governance.rs")
                   plan-sexp: sexp-turn2)))
             (sexp-cycle
              "(aitia-review-plan
                 (scenario \"cyclic-dag\")
                 (depends-on \"step-a\" \"step-b\")
                 (depends-on \"step-b\" \"step-a\"))")
             (r-cycle
              (gitops-review-flow-step
               (.o target-repo: "marlin-agent-core"
                   context-digest: ctx-cas
                   changed-paths: '("crates/marlin-agent-harness/src/live_weaver/governance.rs")
                   plan-sexp: sexp-cycle)))
             (tool-schema (gitops-review-tool-schema)))
        ;; Turn 1 emits teaching kit + DE formal model recommendations + Quint & Lean MR05 templates
        (check-equal? (and (.get r-turn1 dsl-grammar) #t) #t)
        (check-equal? (and (.get r-turn1 sexp-plan-template) #t) #t)
        (check-equal? (and (.get r-turn1 quint-overlay-template) #t) #t)
        (check-equal? (and (.get r-turn1 lean-overlay-template) #t) #t)
        (check-equal? (> (length (.get r-turn1 recommended-formal-models)) 0) #t)
        ;; Turn 2 hits cross-round FunFlow CAS and omits bulky grammar/templates
        (check-equal? (.get (.get r-turn2 shared-prefix) shared-prefix-cas-hit?) #t)
        (check-equal? (.get r-turn2 emit-teaching-kit?) #f)
        (check-equal? (.get r-turn2 dsl-grammar) #f)
        (check-equal? (.get r-turn2 sexp-plan-template) #f)
        (check-equal? (.get r-turn2 quint-overlay-template) #f)
        (check-equal? (.get r-turn2 lean-overlay-template) #f)
        (check-equal? (.get (.get r-turn2 plan-validation) acyclic?) #t)
        (check-equal? (.get (.get r-turn2 ascent-choice-solution) world-count) 1)
        ;; Cyclic depends-on fails closed with 0 surviving worlds and re-emits teaching kit
        (check-equal? (.get (.get r-cycle plan-validation) validated?) #f)
        (check-equal? (.get (.get r-cycle plan-validation) acyclic?) #f)
        (check-equal? (.get (.get r-cycle ascent-choice-solution) choice-status) "unsatisfiable")
        (check-equal? (.get (.get r-cycle ascent-choice-solution) world-count) 0)
        (check-equal? (and (.get r-cycle dsl-grammar) #t) #t)
        (check-equal? (.get r-cycle action-authorized?) #f)
        ;; Single-source-of-truth tool schema projection
        (check-equal? (.get tool-schema name) "aitia_review_step")
        (check-equal? (.get tool-schema read-only?) #t)
        (check-equal? (.get tool-schema action-authorized?) #f)))

    (test-case "ASCENT repro witness verification & ASP Open EDB model recommender"
      (let* ((ctx "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc")
             (itf-d "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd")
             (r-asp
              (gitops-review-flow-step
               (.o target-repo: "marlin-agent-core"
                   context-digest: ctx
                   changed-paths: '("crates/marlin-agent-kernel/src/tx.rs")
                   open-edb-signals: '("toctou-check-mutate" "holds-lock-across-await")
                   repro-witnesses:
                   (list (.o witness-id: "wit-confirmed"
                             model-id: "mvcc-ssi-write-skew"
                             context-digest: ctx
                             itf-trace-digest: itf-d
                             base-repro-failed?: #t
                             patch-repro-passed?: #t
                             patch-g2-findings: 0)
                         (.o witness-id: "wit-unconfirmed"
                             model-id: "mvcc-ssi-write-skew"
                             context-digest: ctx
                             itf-trace-digest: itf-d
                             base-repro-failed?: #f
                             patch-repro-passed?: #t
                             patch-g2-findings: 0)
                         (.o witness-id: "wit-g2-dirty"
                             model-id: "mvcc-ssi-write-skew"
                             context-digest: ctx
                             itf-trace-digest: itf-d
                             base-repro-failed?: #t
                             patch-repro-passed?: #t
                             patch-g2-findings: 2)))))
             (rec-ids (map (lambda (m) (.get m model-id))
                           (.get r-asp recommended-formal-models))))
        (check-equal? (and (member "mvcc-ssi-write-skew" rec-ids) #t) #t)
        (check-equal? (and (member "federated-arbitration-liveness" rec-ids) #t) #t)
        (check-equal? (.get r-asp confirmed-repro-witnesses) '("wit-confirmed"))
        (check-equal? (.get r-asp unconfirmed-repro-witnesses) '("wit-unconfirmed"))
        (check-equal? (.get r-asp g2-dirty-repro-patches) '("wit-g2-dirty"))
        (check-equal? (and (member "de-g2-dirty-repro-patch" (.get r-asp blockers)) #t) #t)
        (check-equal? (.get r-asp action-authorized?) #f)))

    (test-case "Declarative DE interface via Yuanxu init activates only enabled DE modules and monotonic packs"
      (let* ((ctx "sha256:deyuanxu11111111111111111111111111111111111111111111111111111111")
             (unbounded-diff
              (string-append
               "diff --git a/src/queue.rs b/src/queue.rs\n"
               "--- a/src/queue.rs\n"
               "+++ b/src/queue.rs\n"
               "@@ -1,2 +1,3 @@\n"
               " pub fn start() {\n"
               "+    let (_tx, _rx) = tokio::sync::mpsc::unbounded_channel::<u64>();\n"
               " }\n"))
             (r-enabled
              (gitops-review-flow-step
               (.o target-repo: "rust-queue"
                   context-digest: ctx
                   changed-paths: '("src/queue.rs")
                   unstaged-diff: unbounded-diff
                   yuanxu-init-sexp:
                   "(import :tao3k/yuanxu/module-system/selection/init-syntax)
                    (yuanxu! :load-modules \"./library\" mode: explicit mount: Library
                      :profiles (assurance.bounded-proof bound.standard)
                      (backpressure-tokio-rayon))")))
             (r-disabled
              (gitops-review-flow-step
               (.o target-repo: "rust-queue"
                   context-digest: ctx
                   changed-paths: '("src/queue.rs")
                   unstaged-diff: unbounded-diff
                   yuanxu-init-sexp:
                   "(import :tao3k/yuanxu/module-system/selection/init-syntax)
                    (yuanxu! :load-modules \"./library\" mode: explicit mount: Library
                      (defense-profiles))")))
             (dp-en (.get r-enabled de-monitoring-projection))
             (dp-dis (.get r-disabled de-monitoring-projection)))
        (check-equal? (.get dp-en activation-mode) "yuanxu-explicit")
        (check-equal? (.get dp-en enabled-modules) '("backpressure-tokio-rayon"))
        (check-equal? (and (member "unbounded-channel" (.get dp-en required-asp-lenses)) #t) #t)
        (check-equal? (> (.get (.get r-enabled shared-prefix) total-diff-findings) 0) #t)
        (check-equal? (and (member "de-backpressure-tokio-rayon"
                                   (.get (.get r-enabled shared-prefix) rule-packs-applied)) #t) #t)
        ;; When `backpressure-tokio-rayon` is NOT enabled, its pack is NOT activated.
        (check-equal? (.get dp-dis enabled-modules) '("defense-profiles"))
        (check-equal? (.get (.get r-disabled shared-prefix) total-diff-findings) 0)
        (check-equal? (.get r-enabled action-authorized?) #f)
        (check-equal? (.get r-disabled action-authorized?) #f)))

    (test-case "Dynamic verificationDag triggers DE ASCENT MR01-MR08 + AR01-AR05 and FunFlow waves"
      (let* ((good-dag
              `((subject . "marlin-mygo/runtime-async")
                (deModules . ("fenced-coalescing-mailbox"))
                (nodes . (((step . "quint-fence")
                           (obligation . "ob-fence")
                           (method . "de-quint")
                           (claimKind . "bounded-interleaving")
                           (deLibraryRef . "engineering.concurrency.fenced-coalescing-mailbox")
                           (produces . ("itf-trace"))
                           (countermodels . ("stale-overwrite")))
                          ((step . "go-repro")
                           (obligation . "ob-repro")
                           (method . "de-native-oracle")
                           (claimKind . "empirical-mbt-replay")
                           (consumes . ("itf-trace")))))
                (edges . (("quint-fence" "go-repro")))))
             (r-good
              (gitops-review-flow-step
                (.o repo: "."
                    target-repo: "marlin-mygo"
                    base-ref: "HEAD"
                    context-digest: "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                    changed-paths: '("runtime/async/fenced_lane.go")
                    verification-dag: good-dag)))
             (ev-good (.get r-good dynamic-dag-evaluation))
             (bad-dag
              `((subject . "marlin-mygo/runtime-async")
                (nodes . (((step . "llm-fake")
                           (obligation . "ob-fake")
                           (method . "llm-judge")
                           (claimKind . "bounded-interleaving"))))))
             (r-bad
              (gitops-review-flow-step
                (.o repo: "."
                    target-repo: "marlin-mygo"
                    base-ref: "HEAD"
                    context-digest: "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                    changed-paths: '("runtime/async/fenced_lane.go")
                    verification-dag: bad-dag)))
             (ev-bad (.get r-bad dynamic-dag-evaluation)))
        (check-equal? (.get ev-good admitted?) #t)
        (check-equal? (length (.get ev-good funflow-waves)) 2)
        (check-equal? (.get ev-good action-authorized?) #f)
        (check-equal? (.get ev-bad admitted?) #f)
        (check-equal? (.get r-bad choice-accepted?) #f)
        (check (and (member "dynamic-verification-dag-refused" (.get r-bad blockers)) #t) => #t)))

    (test-case "Coding Review Progress Gate: monotonic no-backtracking, strong wrong-direction refutation evidence, and finite Exit Gate"
      (let* ((ctx "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee")
             (wit-bug "sha256:1111111111111111111111111111111111111111111111111111111111111111")
             (wit-refute "sha256:2222222222222222222222222222222222222222222222222222222222222222")
             ;; 1. Attempting to backtrack onto an already-sealed unchanged file MUST be refused!
             (chain-backtrack
              (.o prior-entries:
                  (list (.o entry-id: "DET-001" subject: "src/sealed.ss" recorded-digest: "oid-1"
                            direction: "confirmed-defect" evidence-strength: "strong-dual"
                            evidence-kind: "aitia-9layer-witness" witness-digest: wit-bug loc-weight: 800))
                  subject-states:
                  (list (.o subject: "src/sealed.ss" current-digest: "oid-1" dirty?: #f loc-weight: 800)
                        (.o subject: "src/open.ss" current-digest: "oid-2" dirty?: #f loc-weight: 200))
                  candidate-subjects: '("src/sealed.ss" "src/open.ss")
                  policy: (.o forbid-backtracking?: #t exit-gate-target-pct: 90)))
             (r-bt
              (gitops-review-flow-step
               (.o context-digest: ctx
                   focus-paths: '("src/sealed.ss")
                   evidence-chain: chain-backtrack)))
             ;; 2. Prose-only wrong-direction refutation under strict mode MUST be rejected & NOT prune branch!
             (plan-weak-refute
              "(aitia-review-plan
                 (scenario \"weak-wrong-direction\")
                 (open-branches \"hyp-real-bug\" \"hyp-false-lead\")
                 (probes
                   (probe \"hyp-false-lead\" refutes \"looks fine by eye\")))")
             (r-weak
              (gitops-review-flow-step
               (.o context-digest: ctx
                   strict-refutation-evidence?: #t
                   plan-sexp: plan-weak-refute)))
             ;; 3. Strong executable refutation witness seals wrong direction, prunes branch, and hits Exit Gate!
             (plan-strong-refute
              (string-append
               "(aitia-review-plan\n"
               "  (scenario \"strong-wrong-direction\")\n"
               "  (open-branches \"hyp-real-bug\" \"hyp-false-lead\")\n"
               "  (probes\n"
               "    (probe \"hyp-false-lead\" refutes \"O0==O1 identical\"\n"
               "      (evidence-kind \"differential-o0-o1\")\n"
               "      (evidence-digest \"" wit-refute "\"))))"))
             (chain-exit
              (.o prior-entries:
                  (list (.o entry-id: "DET-001" subject: "src/sealed.ss" recorded-digest: "oid-1"
                            direction: "confirmed-defect" evidence-strength: "strong-dual"
                            evidence-kind: "aitia-9layer-witness" witness-digest: wit-bug loc-weight: 800)
                        (.o entry-id: "REF-001" subject: "src/open.ss" recorded-digest: "oid-2"
                            direction: "wrong-direction-refuted" evidence-strength: "strong-executable"
                            evidence-kind: "differential-o0-o1" witness-digest: wit-refute loc-weight: 200))
                  subject-states:
                  (list (.o subject: "src/sealed.ss" current-digest: "oid-1" dirty?: #f loc-weight: 800)
                        (.o subject: "src/open.ss" current-digest: "oid-2" dirty?: #f loc-weight: 200))
                  candidate-subjects: '("src/sealed.ss" "src/open.ss")
                  requested-subjects: '()
                  policy: (.o forbid-backtracking?: #t exit-gate-target-pct: 90)))
             (r-exit
              (gitops-review-flow-step
               (.o context-digest: ctx
                   evidence-chain: chain-exit
                   plan-sexp: plan-strong-refute))))
        ;; Backtracking refused mechanically
        (check-equal? (.get r-bt choice-accepted?) #f)
        (check (and (member "evidence-chain-backtrack-forbidden" (.get r-bt blockers)) #t) => #t)
        (check-equal? (.get (.get r-bt progress-review) review-phase-decision) "refused-backtrack")
        (check-equal? (.get (.get r-bt progress-review) unexplored-frontier) '("src/open.ss"))
        ;; Weak wrong-direction refutation refused & branch NOT pruned (still 2 worlds!)
        (check-equal? (.get r-weak choice-accepted?) #f)
        (check (and (member "wrong-direction-lacks-strong-evidence" (.get r-weak blockers)) #t) => #t)
        (check-equal? (length (.get r-weak weak-refutations-rejected)) 1)
        (check-equal? (.get (.get r-weak ascent-choice-solution) world-count) 2)
        ;; Strong wrong-direction refutation prunes to 1 world & reaches finite Exit Gate!
        (check-equal? (.get r-exit choice-accepted?) #t)
        (check-equal? (.get r-exit weak-refutations-rejected) '())
        (check-equal? (.get (.get r-exit ascent-choice-solution) world-count) 1)
        (check-equal? (.get (.get r-exit progress-review) loc-coverage-pct) 100)
        (check-equal? (.get (.get r-exit progress-review) exit-gate-reached?) #t)
        (check-equal? (.get (.get r-exit progress-review) review-phase-decision) "exit-gate-reached")
        (check (and (member "complete-exit-gate-review" (map (lambda (c) (.get c choice-id)) (.get r-exit choices))) #t) => #t)
        (check-equal? (.get r-exit action-authorized?) #f)))

    (test-case "Sticky session preserves discharged Quint/Lean formal evidence and evidenceChain across Stage 4 turns"
      (let* ((ctx "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff")
             (sid "sticky-gap3-gap4-test-session")
             (wit-bug "sha256:1111111111111111111111111111111111111111111111111111111111111111")
             (chain
              (.o prior-entries:
                  (list (.o entry-id: "DET-001" subject: "src/sealed.ss" recorded-digest: "oid-1"
                            direction: "confirmed-defect" evidence-strength: "strong-dual"
                            evidence-kind: "aitia-9layer-witness" witness-digest: wit-bug loc-weight: 500))
                  subject-states:
                  (list (.o subject: "src/sealed.ss" current-digest: "oid-1" dirty?: #f loc-weight: 500)
                        (.o subject: "src/open.ss" current-digest: "oid-2" dirty?: #f loc-weight: 500))
                  candidate-subjects: '("src/sealed.ss" "src/open.ss")
                  policy: (.o forbid-backtracking?: #t exit-gate-target-pct: 90)))
             (de-cfg "(de-config (subdomains \"api-contracts\") (formal-libraries (quint (enable #t)) (lean (enable #t))))")
             (asc-ov "(ascent-overlay (obligation \"ob-itf\" (when-subdomain \"api-contracts\") (method \"de-quint\") (evidence \"ev:quint-itf\")) (obligation \"ob-repro\" (when-subdomain \"api-contracts\") (method \"de-native-oracle\") (evidence \"ev:repro-witness\")))")
             (r-stage2
              (gitops-review-flow-step
               (.o context-digest: ctx
                   session-id: sid
                   focus-paths: '("src/open.ss")
                   evidence-chain: chain
                   de-config-sexp: de-cfg
                   ascent-rules-sexp: asc-ov
                   formal-models:
                   (list (.o model-id: "CastModel.qnt" library-package: "@deterministic-engineering/quint-models"
                             context-digest: ctx passed?: #t countermodel-verified?: #t proof-clean?: #t)
                         (.o model-id: "CastProof.lean" library-package: "@deterministic-engineering/lean-models"
                             context-digest: ctx passed?: #t countermodel-verified?: #t proof-clean?: #t)))))
             ;; Stage 4 turn omits deConfig/ascentRules/formalModels/evidenceChain — sticky session MUST carry all!
             (r-stage4
              (gitops-review-flow-step
               (.o context-digest: ctx
                   session-id: sid
                   focus-paths: '("src/open.ss"))))
             ;; Backtrack turn omits evidenceChain too — sticky evidenceChain MUST still refuse!
             (r-stage4-bt
              (gitops-review-flow-step
               (.o context-digest: ctx
                   session-id: sid
                   focus-paths: '("src/sealed.ss")))))
        (check-equal? (.get r-stage2 de-config-quint-discharged?) #t)
        (check-equal? (.get r-stage2 de-config-lean-discharged?) #t)
        ;; Stage 4 retains Quint + Lean discharged state and ob-itf discharged!
        (check-equal? (.get r-stage4 de-config-quint-discharged?) #t)
        (check-equal? (.get r-stage4 de-config-lean-discharged?) #t)
        (check (and (member "ob-itf" (.get (.get r-stage4 ascent-overlay-evaluation) discharged-obligations)) #t) => #t)
        (check-equal? (.get (.get r-stage4 progressive-library-mount) disclosed?) #f)
        ;; Sticky evidenceChain refuses backtracking on Stage 4 even when omitted in request!
        (check-equal? (.get r-stage4-bt choice-accepted?) #f)
        (check (and (member "evidence-chain-backtrack-forbidden" (.get r-stage4-bt blockers)) #t) => #t)))))
