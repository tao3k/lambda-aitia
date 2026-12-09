;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Aitia owns the meaning of obligation dependencies; Agentic AI Lab owns Graph
;;; ordering, reachability and cycle algorithms. No verifier runs here.

(import (only-in :clan/poo/object .ref)
        (only-in :gerbil/core list-sort)
        :std/list/list
        (only-in :tao3k/yuanxu/graph/types
                 yuanxu-graph yuanxu-graph-edge yuanxu-graph-node)
        "types.ss")

(export assurance-verification-dependency-graph)

(def (canonical-ids (ids :~ list?))
  (list-sort string<? (delete-duplicates/hash ids)))

(def (obligation-node? (nodes :~ list?) (identity : :string)) => :boolean
  (if (let ((node
             (find (lambda (candidate)
                     (string=? (.ref candidate 'identity) identity))
                   nodes)))
        (and node (assurance-obligation? node)))
    #t #f))

;;; Returns a POO Graph and the direct prerequisite IDs for each planned
;;; obligation. A prerequisite outside the affected set remains visible to
;;; the planner; it is never presumed discharged by an older plan.
(def (assurance-verification-dependency-graph snapshot obligation-ids)
  (unless (and (assurance-snapshot? snapshot)
               (list? obligation-ids)
               (every assurance-text? obligation-ids))
    (error "invalid verification dependency projection"))
  (let* ((ids (canonical-ids obligation-ids))
         (nodes (.ref snapshot 'nodes))
         (relations (.ref snapshot 'relations))
         (prerequisites
          (map
           (lambda (id)
             (cons id
                   (canonical-ids
                    (map (lambda (relation) (.ref relation 'target))
                         (filter
                          (lambda (relation)
                            (and (eq? (.ref relation 'plane) 'structural)
                                 (eq? (.ref relation 'relation) 'depends-on)
                                 (string=? (.ref relation 'source) id)
                                 (obligation-node?
                                  nodes (.ref relation 'target))))
                          relations)))))
           ids))
         (edges
          (concatenate
           (map
            (lambda (entry)
              (map (lambda (prerequisite)
                     (yuanxu-graph-edge prerequisite (car entry)
                                          'depends-on))
                   (filter (lambda (prerequisite)
                             (member prerequisite ids))
                           (cdr entry))))
            prerequisites)))
         (graph-value
          (yuanxu-graph
           (string-append (.ref snapshot 'graph-identity) "/verification")
           (map yuanxu-graph-node ids)
           edges
           (list (cons 'semantic-owner 'lambda-aitia)
                 (cons 'graph-owner 'agentic-ai-lab)
                 (cons 'purpose 'verification-dependencies)))))
    (values graph-value prerequisites)))
