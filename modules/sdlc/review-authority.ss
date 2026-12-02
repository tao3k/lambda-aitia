;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;;
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later
;;;
;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Native SDLC authority review. Technical success and authority are separate.
(import (only-in :clan/poo/type validate)
        :clan/poo/object :std/list/list
        :tao3k/yuanxu/contribution/verification
        "types.ss")
(export SdlcHistorySource SdlcHistoryDiscovery sdlc-history-source sdlc-history-discovery
        sdlc-history-request sdlc-review-approval sdlc-approval-request
        sdlc-review-authority-adapter sdlc-review-authority-gate sdlc-review-authority-snapshot)
(def (texts (names :~ list?)) => :list (map (lambda (name) (sdlc-record-field name type-predicate: sdlc-text?)) names))
(def SdlcHistorySource
  (sdlc-record-type 'sdlc/history-source direct-superclasses: (list SdlcIdentified)
    direct-slots: (append (texts '(owner view artifact-digest))
      (list (sdlc-record-field 'available? type-predicate: boolean?)))))
(def (source? value) => :boolean (if (sdlc-record? SdlcHistorySource value) #t #f))
(def SdlcHistoryDiscovery
  (sdlc-record-type 'sdlc/history-discovery direct-superclasses: (list SdlcBoundFact SdlcIdentified)
    direct-slots: (append (texts '(directory policy artifact-digest))
      (list
        (sdlc-record-field 'required type-predicate:
          (lambda (xs) (and (pair? xs) (list? xs) (every sdlc-text? xs) (= (length xs) (length (delete-duplicates/hash xs))))))
        (sdlc-record-field 'sources type-predicate:
          (lambda (xs) (and (list? xs) (every source? xs))))))))
(def (bound? a b) => :boolean
  (if (every (lambda (key) (equal? (.ref a key) (.ref b key))) '(subject revision scope)) #t #f))
(def (slots value (names :~ list?)) => :list (map (lambda (key) (.ref value key)) names))
(def (sdlc-history-source (id : :string) (owner-value : :string) (view-value : :string)
                          (digest-value : :string) available-value)
  (validate SdlcHistorySource
    (.o (:: @ (.ref SdlcHistorySource 'proto)) identity: (string-copy id)
        owner: (string-copy owner-value) view: (string-copy view-value) artifact-digest: (string-copy digest-value) available?: available-value)))
(def (sdlc-history-discovery (id : :string) project (directory-value : :string)
                             (policy-value : :string) (required-values :~ list?)
                             (source-values :~ list?) (digest-value : :string))
  (unless (sdlc-project? project) (error "history discovery requires an SDLC project"))
  (validate SdlcHistoryDiscovery
    (.o (:: @ (.ref SdlcHistoryDiscovery 'proto)) identity: (string-copy id)
        subject: (string-copy (.ref project 'subject)) revision: (string-copy (.ref project 'revision)) scope: (string-copy (.ref project 'scope))
        directory: (string-copy directory-value) policy: (string-copy policy-value) required: (map string-copy required-values) sources: (append source-values '()) artifact-digest: (string-copy digest-value))))
(def (request project (purpose-value : :symbol) payload)
  (validate SdlcVerificationRequest
    (.o (:: @ (.ref SdlcVerificationRequest 'proto))
        subject: (string-copy (.ref project 'subject)) revision: (string-copy (.ref project 'revision)) scope: (string-copy (.ref project 'scope))
        purpose: purpose-value facts: payload)))
(def (sdlc-history-request discovery)
  (unless (sdlc-record? SdlcHistoryDiscovery discovery) (error "invalid native history discovery"))
  (request discovery 'history-discovery (let (selected-discovery discovery) (.o discovery: selected-discovery))))
(def (sdlc-review-approval (id : :string) project (standard-value : :string)
                           (requirement-value : :string) (signer-value : :string)
                           (record-value : :string) decision-value (target-value : :string))
  (unless (sdlc-project? project) (error "approval requires an SDLC project"))
  (validate SdlcAuthorityAttestation
    (.o (:: @ (.ref SdlcAuthorityAttestation 'proto)) identity: (string-copy id)
        subject: (string-copy (.ref project 'subject)) revision: (string-copy (.ref project 'revision)) scope: (string-copy (.ref project 'scope))
        standard: (string-copy standard-value) requirement: (string-copy requirement-value)
        request: (string-copy target-value) authority: 'disposition-reviewer signer: (string-copy signer-value) record: (string-copy record-value) decision: decision-value)))
(def (sdlc-approval-request approval discovery content-value policy-value supersedes: (prior-records '()) references: (reference-values '()))
  (unless (and (sdlc-authority-attestation? approval) (sdlc-record? SdlcHistoryDiscovery discovery)
               (bound? approval discovery) (sdlc-text? content-value) (sdlc-text? policy-value)
               (list? reference-values)
               (every (lambda (r) (and (list? r) (= (length r) 2) (sdlc-text? (car r)) (sdlc-artifact-digest? (cadr r)))) reference-values)
               (list? prior-records) (every sdlc-text? prior-records)
               (= (length prior-records) (length (delete-duplicates/hash prior-records))))
    (error "approval is not bound to native history/project"))
  (let ((selected-approval approval) (selected-discovery discovery))
    (request approval 'disposition-approval
      (.o approval: selected-approval discovery: selected-discovery content: (string-copy content-value) policy: (string-copy policy-value) supersedes: (map string-copy prior-records) references: (map (lambda (pair) (map string-copy pair)) reference-values)))))
(def (discovery-data discovery) => :list
  (append (slots discovery '(identity subject revision scope directory policy required artifact-digest))
    (list (map (lambda (source) (slots source '(identity owner view artifact-digest available?))) (.ref discovery 'sources)))))
(def (sdlc-review-authority-snapshot value)
  (unless (sdlc-verification-request? value) (error "invalid native authority request"))
  (def facts (.ref value 'facts))
  (def discovery (.ref facts 'discovery))
  (unless (and (sdlc-record? SdlcHistoryDiscovery discovery) (bound? discovery value))
    (error "history request binding differs"))
  (def data
    (case (.ref value 'purpose)
      ((history-discovery) (discovery-data discovery))
      ((disposition-approval)
       (let (approval (.ref facts 'approval))
       (unless (and (sdlc-authority-attestation? approval) (bound? approval value)) (error "approval binding differs"))
       (list (discovery-data discovery) (.ref facts 'content) (.ref facts 'policy) (.ref facts 'supersedes) (.ref facts 'references)
         (slots approval '(identity subject revision scope standard requirement request authority signer record decision)))))
      (else (error "unsupported SDLC authority purpose"))))
  (call-with-output-string (lambda (port) (write (list 'sdlc-review-authority/v1 (.ref value 'purpose) data) port))))
(def (sdlc-review-authority-adapter (id : :string) (operation : :procedure))
  (yuanxu-verification-adapter id operation sdlc-review-authority-snapshot))
(def (complete? discovery) => :boolean
  (def required (.ref discovery 'required))
  (def sources (.ref discovery 'sources))
  (if (and (= (length sources) (length required))
           (= (length sources) (length (delete-duplicates/hash (map (lambda (s) (.ref s 'identity)) sources))))
           (every (lambda (s) (and (.ref s 'available?) (member (.ref s 'identity) required) #t)) sources))
    #t #f))
(def (sdlc-review-authority-gate technical discovery approval-requests adapter (receipts :~ list?) (now : :integer) policy: active-policy)
  (unless (and (sdlc-record? SdlcHistoryDiscovery discovery) (equal? active-policy (.ref discovery 'policy))
               (list? approval-requests) (every sdlc-verification-request? approval-requests))
    (error "invalid native authority gate binding"))
  (def discovery-request (sdlc-history-request discovery))
  (def discovered (and (complete? discovery)
    (any (lambda (r) (yuanxu-verification-valid? adapter r discovery-request now)) receipts)))
  (def (verified? request) => :boolean
    (if (and (eq? (.ref request 'purpose) 'disposition-approval) (bound? request discovery)
             (equal? (discovery-data (.ref (.ref request 'facts) 'discovery)) (discovery-data discovery))
             (any (lambda (r) (yuanxu-verification-valid? adapter r request now)) receipts))
      #t #f))
  (def verified (filter verified? approval-requests))
  (def approvals (filter (lambda (r)
    (def facts (.ref r 'facts))
    (and (equal? (.ref facts 'policy) active-policy)
         (eq? (.ref (.ref facts 'approval) 'decision) 'approved))) verified))
  ;; Negative decisions persist across policy changes. Only an authenticated
  ;; current-policy approval explicitly naming their record can supersede them.
  (def denials (filter (lambda (r)
    (def approval (.ref (.ref r 'facts) 'approval))
    (and (eq? (.ref approval 'decision) 'rejected)
         (not (any (lambda (a) (member (.ref approval 'identity) (.ref (.ref a 'facts) 'supersedes))) approvals)))) verified))
  (def missing-negative
    (any (lambda (r) (and (eq? (.ref (.ref (.ref r 'facts) 'approval) 'decision) 'rejected)
                         (not (verified? r)))) approval-requests))
  (def status-value
    (cond ((not (.ref technical 'admitted?)) 'requirements-blocked)
          ((not discovered) 'history-discovery-required)
          ((pair? denials) 'approval-rejected)
          ((or missing-negative (null? approvals)) 'approval-verification-required)
          (else 'review-admitted)))
  (let (selected-technical technical)
    (.o status: status-value admitted?: (eq? status-value 'review-admitted)
        technical: selected-technical history-verified?: (and discovered #t)
        approval-verified?: (eq? status-value 'review-admitted) release-authorized?: #f)))
