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
        (only-in :deterministic-engineering/library/verification-flow/monitoring-projection
                 DeModuleMonitoringCatalog
                 lookup-de-monitoring-spec
                 project-yuanxu-init-intent
                 project-de-monitoring-from-yuanxu-intent)
        (only-in :deterministic-engineering/library/verification-flow/dynamic-dag
                 DeFormalLibraryCatalog
                 lookup-de-formal-library-entry
                 project-formal-library-catalog-for-modules
                 evaluate-dynamic-verification-dag))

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
  (.o catalog: DeModuleMonitoringCatalog
      lookup-spec: lookup-de-monitoring-spec
      project-yuanxu-intent: project-yuanxu-init-intent
      project-monitoring: project-de-monitoring-from-yuanxu-intent
      formal-library-catalog: DeFormalLibraryCatalog
      lookup-formal-library: lookup-de-formal-library-entry
      project-formal-library: project-formal-library-catalog-for-modules
      evaluate-dynamic-dag: evaluate-dynamic-verification-dag))
