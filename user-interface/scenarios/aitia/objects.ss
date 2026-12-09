;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

(import (only-in :clan/poo/object .ref)
        (only-in :clan/poo/mop .new)
        (only-in :tao3k/agentic-ai-lab/modules/funflow/scenario Scenario)
        (only-in :tao3k/yuanxu/profile-composition/profile-bundle
                 profiles compose yuanxu-select-module-profiles))
(export make-aitia-scenario)

(def (make-aitia-scenario project-module)
  (.new Scenario name: 'aitia
        config: (compose profiles
                  (yuanxu-select-module-profiles
                    project-module (.ref project-module 'identity) '(default)))))
