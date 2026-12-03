;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Declarative upstream interface bridging `:deterministic-engineering` and
;;; `:tao3k/yuanxu` into `lambda-aitia` (mirroring Marlin's `scheme/interface.ss`
;;; pattern for `agentic-ai-lab` and NixOS `nixosModules` user interfaces).
;;;
;;; Boundary:
;;;   - `Deterministic Engineering` owns all domain modules, tags, profiles,
;;;     `programs.deterministic-engineering.*` defaults, and monitoring projections.
;;;   - `lambda-aitia` NEVER duplicates DE catalogs; it imports DE's Scheme
;;;     modules here and composes them declaratively in FunFlow + ASCENT.

(import (only-in :clan/poo/object .o)
        (only-in :tao3k/yuanxu/configuration/json config-defaults)
        (rename-in (only-in :deterministic-engineering/config Config)
                   (Config DeDefaultConfig))
        (only-in :deterministic-engineering/library/verification-flow/objects
                 FormalMethodResponsibilityMatrix
                 route-formal-method-for-obligation)
        (only-in :deterministic-engineering/library/verification-flow/monitoring-projection
                 DeModuleMonitoringCatalog
                 lookup-de-monitoring-spec
                 project-yuanxu-init-intent
                 project-de-monitoring-from-yuanxu-intent)
        (only-in :deterministic-engineering/library/verification-flow/dynamic-dag
                 DeFormalLibraryCatalog
                 lookup-de-formal-library-entry
                 project-formal-library-catalog-for-modules
                 evaluate-dynamic-verification-dag)
        (only-in :deterministic-engineering/library/org-contracts/org-catalog
                 parse-de-org-catalog
                 resolve-de-subdomain-toggles
                 subdomain-active-for-scanner?
                 merge-dynamic-de-org-projection)
        (only-in :deterministic-engineering/library/org-contracts/contract-validator
                 parse-de-rule-id-contract
                 parse-de-org-dossier-contract
                 validate-org-dossier-draft
                 project-llm-org-contract)
        (only-in :deterministic-engineering/library/org-contracts/adp-metrics
                 scan-repo-sources-adp-metrics)
        (only-in :deterministic-engineering/library/org-contracts/config-resolver
                 parse-de-config-org
                 parse-de-config-sexp
                 parse-de-config-json
                 load-de-config-json-file
                 quint-bound->max-steps
                 resolve-de-config-overlay
                 project-de-config-schema)
        (only-in :deterministic-engineering/library/org-contracts/ascent-overlay
                 parse-ascent-overlay-org
                 parse-ascent-overlay-sexp
                 evaluate-ai-ascent-overlay)
        (only-in :deterministic-engineering/library/org-contracts/progressive-library-mount
                 project-progressive-library-mount-org)
        (only-in :deterministic-engineering/library/org-contracts/formal-overlay-gate
                 evaluate-lean-overlay-semantics
                 evaluate-quint-overlay-semantics))

(export DeDefaultConfig
        DeConfigInterface
        DeVerificationMonitoring
        de-merge-user-config)

(def (de-merge-user-config user-config)
  (config-defaults DeDefaultConfig user-config))

(def DeConfigInterface
  (.o defaults: DeDefaultConfig
      merge: de-merge-user-config))

(def DeVerificationMonitoring
  (.o bind-these: #f
      catalog: DeModuleMonitoringCatalog
      lookup-spec: lookup-de-monitoring-spec
      project-yuanxu-intent: project-yuanxu-init-intent
      project-monitoring: project-de-monitoring-from-yuanxu-intent
      formal-library-catalog: DeFormalLibraryCatalog
      lookup-formal-library: lookup-de-formal-library-entry
      project-formal-library: project-formal-library-catalog-for-modules
      formal-method-matrix: FormalMethodResponsibilityMatrix
      route-formal-method: route-formal-method-for-obligation
      evaluate-dynamic-dag: evaluate-dynamic-verification-dag
      parse-org-catalog: parse-de-org-catalog
      resolve-subdomain-toggles: resolve-de-subdomain-toggles
      subdomain-active-for-scanner?: subdomain-active-for-scanner?
      merge-dynamic-org-projection: merge-dynamic-de-org-projection
      parse-rule-id-contract: parse-de-rule-id-contract
      parse-org-dossier-contract: parse-de-org-dossier-contract
      validate-org-dossier-draft: validate-org-dossier-draft
      project-llm-org-contract: project-llm-org-contract
      scan-repo-sources-adp-metrics: scan-repo-sources-adp-metrics
      parse-de-config-org: parse-de-config-org
      parse-de-config-sexp: parse-de-config-sexp
      parse-de-config-json: parse-de-config-json
      load-de-config-json-file: load-de-config-json-file
      quint-bound->max-steps: quint-bound->max-steps
      resolve-de-config-overlay: resolve-de-config-overlay
      project-de-config-schema: project-de-config-schema
      parse-ascent-overlay-org: parse-ascent-overlay-org
      parse-ascent-overlay-sexp: parse-ascent-overlay-sexp
      evaluate-ai-ascent-overlay: evaluate-ai-ascent-overlay
      project-progressive-library-mount-org: project-progressive-library-mount-org
      evaluate-lean-overlay-semantics: evaluate-lean-overlay-semantics
      evaluate-quint-overlay-semantics: evaluate-quint-overlay-semantics))
