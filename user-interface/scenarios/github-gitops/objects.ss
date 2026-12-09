;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; -*- Gerbil -*-
;;; Delivery and NASA Profile composition for the GitHub scenario.
(import (only-in :clan/poo/object .get .ref)
        (only-in :clan/poo/mop .new)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/scenario Scenario)
        (only-in :tao3k/yuanxu/profile-composition/profile-bundle
                 profiles compose yuanxu-select-module-profiles))
(export make-github-gitops-scenario)

(def (make-github-gitops-scenario delivery nasa)
  (def delivery-module (.get delivery profile-module))
  (def nasa-module (.get nasa profile-module))
  (.new Scenario name: 'github-gitops-sdlc
        config: (compose profiles
                  (yuanxu-select-module-profiles
                    delivery-module (.ref delivery-module 'identity)
                    '(actions dev staging production))
                  (yuanxu-select-module-profiles
                    nasa-module (.ref nasa-module 'identity)
                    '(npr-7150.2)))))
