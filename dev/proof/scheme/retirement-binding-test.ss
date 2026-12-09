;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

(import :std/test
        (only-in :std/misc/ports read-all-as-string)
        (only-in :clan/poo/object .get .ref)
        (only-in :std/source this-source-file)
        (only-in :tao3k/yuanxu/module-system/feature/source-lock-feature source-lock-payload-digest)
        (only-in :lambda-aitia/init lambda-aitia.init.exports))
(export retirement-binding-test)

(def retirement (.get lambda-aitia.init.exports scenarios job-retirement-contract))
(def job-retirement-contract (.get retirement contract))
(def job-retirement-safety (.get retirement guarantee))
(def job-retirement-quint-sources (.get retirement quint-sources))
(def job-retirement-lean-sources (.get retirement lean-sources))
(def job-retirement-scheme-sources (.get retirement scheme-sources))

(def assurance (.get lambda-aitia.init.exports modules assurance))
(def assurance-artifact (.get assurance artifact))
(def assurance-canonical-digest (.get assurance digest))
(def assurance-snapshot (.get assurance snapshot))
(def sdlc (.get lambda-aitia.init.exports modules sdlc))
(def sdlc-design-assumption (.get sdlc design-assumption))
(def sdlc-design-contract (.get sdlc design-contract))
(def sdlc-design-contract-digest (.get sdlc design-contract-digest))
(def sdlc-design-implementation-link (.get sdlc design-implementation-link))
(def sdlc-design-implementation-review (.get sdlc design-implementation-review))

(def root (path-expand "../../.." (path-directory (this-source-file))))

;;; IO belongs to the qualification fixture, not the public design value.
;;; Hash every member before making one group artifact: changing any model,
;;; config, imported helper or proof source invalidates the declared source cut.
(def (source-group-digest (paths :~ list?))
  (assurance-canonical-digest
   (map (lambda (path)
          (list path (source-lock-payload-digest
                      (call-with-input-file (path-expand path root) read-all-as-string)))) paths)))
(def (source (id : :string) (digest : :string))
  (assurance-artifact id "r1" 'supported digest
                      owner: "lambda-aitia" media-kind: 'formal-source
                      provenance: '("repository-source-bytes")))
(def quint-source (source "retirement/quint" (source-group-digest job-retirement-quint-sources)))
(def lean-source (source "retirement/lean" (source-group-digest job-retirement-lean-sources)))
(def scheme-source (source "retirement/scheme" (source-group-digest job-retirement-scheme-sources)))
(def (snapshot quint lean scheme)
  (assurance-snapshot
   "retirement/formal-cut" "cut-1" "retirement/formal-sources"
   '(("retirement/quint" . "r1") ("retirement/lean" . "r1")
     ("retirement/scheme" . "r1")) '()
   "retirement/design-r1" "formal-review" "r1" (list quint lean scheme) '()))
(def source-cut (snapshot quint-source lean-source scheme-source))
(def links
  (map (lambda (artifact)
         (sdlc-design-implementation-link
          job-retirement-contract job-retirement-safety artifact source-cut))
       (list quint-source lean-source scheme-source)))

(def retirement-binding-test
  (test-suite "Retirement POO contract to formal source binding"
    (test-case "three source cuts bind one declaration without granting conformance"
      (let (review (sdlc-design-implementation-review
                    job-retirement-contract source-cut links))
        (check (.ref review 'mapping-current?) => #t)
        (for-each
         (lambda (link)
           (check (.ref link 'contract) => "job-executor/retirement")
           (check (.ref link 'contract-revision) => "r1")
           (check (.ref link 'contract-digest)
                  => (sdlc-design-contract-digest job-retirement-contract))) links)
        (check (.ref review 'implementation-conforms?) => #f)
        (check (.ref review 'evidence-admitted?) => #f)
        (check (.ref review 'release-authorized?) => #f)))
    (test-case "same-revision Quint source mutation invalidates the joined mapping"
      (let* ((changed (source "retirement/quint" (source-lock-payload-digest "changed model")))
             (review (sdlc-design-implementation-review
                       job-retirement-contract (snapshot changed lean-source scheme-source) links)))
        (check (.ref review 'mapping-current?) => #f)
        (check (length (.ref review 'blocked-links)) => 3)
        (check (.ref (car (.ref review 'blocked-links)) 'blocker) => 'snapshot-changed)))
    (test-case "same-revision Lean source mutation also invalidates the mapping"
      (let* ((changed (source "retirement/lean" (source-lock-payload-digest "changed law")))
             (review (sdlc-design-implementation-review
                       job-retirement-contract (snapshot quint-source changed scheme-source) links)))
        (check (.ref review 'mapping-current?) => #f)
        (check (length (.ref review 'blocked-links)) => 3)
        (check (.ref (car (.ref review 'blocked-links)) 'blocker) => 'snapshot-changed)))
    (test-case "same-revision Scheme implementation mutation invalidates the mapping"
      (let* ((changed (source "retirement/scheme" (source-lock-payload-digest "changed Host")))
             (review (sdlc-design-implementation-review
                       job-retirement-contract (snapshot quint-source lean-source changed) links)))
        (check (.ref review 'mapping-current?) => #f)
        (check (length (.ref review 'blocked-links)) => 3)
        (check (.ref (car (.ref review 'blocked-links)) 'blocker) => 'snapshot-changed)))
    (test-case "a changed design premise cannot reuse either formal link"
      (let* ((changed
              (sdlc-design-contract
               "job-executor/retirement" "r1" "RFC/0004/retirement-ingress"
               (.ref job-retirement-contract 'responsibilities)
               (.ref job-retirement-contract 'owned-state) '()
               (cons (sdlc-design-assumption "distributed-fence" "a1"
                       "Closing and epoch advancement may be separate operations.")
                     (.ref job-retirement-contract 'assumptions))
               (list job-retirement-safety) '()))
             (review (sdlc-design-implementation-review changed source-cut links)))
        (check (.ref review 'mapping-current?) => #f)
        (check (length (.ref review 'blocked-links)) => 3)
        (for-each (lambda (link) (check (.ref link 'blocker) => 'contract-changed))
                  (.ref review 'blocked-links))))))
