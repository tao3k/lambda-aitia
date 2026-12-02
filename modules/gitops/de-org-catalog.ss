;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Pure Scheme Dynamic `.org` DE Engineering Library Catalog Parser,
;;; Toggleable Subdomain Resolver & Natural-Language / Signal Matcher.
;;;
;;; Architectural Contract:
;;;   - Rust (`de_library_loader.rs`) is strictly a thin transport that fetches
;;;     the raw `.org` catalog text from a pinned Git REV (`DE_LIBRARY_ROOT` /
;;;     `DE_LIBRARY_REV`) and computes its SHA-256 digest.
;;;   - Scheme owns 100% of `.org` headline/property parsing, `:SUBDOMAIN:` /
;;;     `:DEFAULT_TOGGLE:` toggle resolution (`auto`, `all`, `sub1,sub2`,
;;;     `+sub,-sub`), natural-language trigger matching, language/path/ASP-lens
;;;     scoring, and dynamic merging into `DeMonitoringProjection.`.
;;;   - Zero I/O, zero `eval`, fail-closed on malformed/oversized inputs.

(import (only-in :clan/poo/object .def .o .ref .slot? object?)
        (only-in :gerbil/core string-contains string-join string-suffix?)
        (only-in :std/list/list append-map delete-duplicates/hash filter filter-map)
        (only-in :std/string/misc string-trim string-prefix?))

(export DeOrgCatalogEntry.
        parse-de-org-catalog
        resolve-de-subdomain-toggles
        subdomain-active-for-scanner?
        match-de-org-catalog-entries
        merge-dynamic-de-org-projection)

(def +max-de-org-catalog-bytes+ 262144)

(def (opt-slot obj key default)
  (if (and (object? obj) (.slot? obj key))
    (.ref obj key)
    default))

(def (non-empty-str? v)
  (and (string? v) (> (string-length v) 0)))

(def (str-has-ci? hay needle)
  (and (non-empty-str? hay)
       (non-empty-str? needle)
       (if (string-contains (string-downcase hay) (string-downcase needle)) #t #f)))

(def (split-lines text)
  (if (not (string? text))
    '()
    (let ((len (string-length text)))
      (let loop ((i 0) (start 0) (acc '()))
        (cond
         ((>= i len)
          (reverse (cons (substring text start len) acc)))
         ((char=? (string-ref text i) #\newline)
          (let* ((end (if (and (> i start) (char=? (string-ref text (- i 1)) #\return))
                        (- i 1) i)))
            (loop (+ i 1) (+ i 1) (cons (substring text start end) acc))))
         (else (loop (+ i 1) start acc)))))))

(def (split-csv text)
  (if (not (string? text))
    '()
    (let ((len (string-length text)))
      (let loop ((i 0) (start 0) (acc '()))
        (cond
         ((>= i len)
          (let ((item (string-trim (substring text start len))))
            (reverse (if (non-empty-str? item) (cons item acc) acc))))
         ((char=? (string-ref text i) #\,)
          (let ((item (string-trim (substring text start i))))
            (loop (+ i 1) (+ i 1) (if (non-empty-str? item) (cons item acc) acc))))
         (else (loop (+ i 1) start acc)))))))

(.def DeOrgCatalogEntry.
  kind: 'deterministic-engineering.org-catalog-entry.v1
  entry-id: ""
  module-id: ""
  subdomain: "adp-core"
  default-toggle: "auto"
  title: ""
  pathology: ""
  mutability: ""
  g2-class: ""
  severity: "medium"
  languages: '()
  nl-triggers: '()
  path-tokens: '()
  asp-lenses: '()
  quint-model-id: ""
  quint-module: ""
  quint-import-path: ""
  lean-module: ""
  invariants: '()
  oracle-profiles: '()
  guidance: "")

(def (parse-property-line line)
  ;; Parses `:KEY: value` inside a `:PROPERTIES:` drawer.
  (let ((t (string-trim line)))
    (if (and (>= (string-length t) 4)
             (char=? (string-ref t 0) #\:))
      (let loop ((i 1))
        (cond
         ((>= i (string-length t)) #f)
         ((char=? (string-ref t i) #\:)
          (let ((k (string-upcase (substring t 1 i)))
                (v (string-trim (substring t (+ i 1) (string-length t)))))
            (and (non-empty-str? k) (cons k v))))
         (else (loop (+ i 1)))))
      #f)))

(def (finalize-org-entry title props body-lines)
  (let ((mid (or (hash-get props "DE_MODULE") "")))
    (if (not (non-empty-str? mid))
      #f
      (.o (:: @ DeOrgCatalogEntry.)
          (entry-id := (or (hash-get props "ID") (string-append "de-mod:" mid)))
          (module-id := mid)
          (subdomain := (string-downcase (or (hash-get props "SUBDOMAIN") "adp-core")))
          (default-toggle := (string-downcase (or (hash-get props "DEFAULT_TOGGLE") "auto")))
          (title := title)
          (pathology := (or (hash-get props "PATHOLOGY") ""))
          (mutability := (or (hash-get props "MUTABILITY") ""))
          (g2-class := (or (hash-get props "G2_CLASS") ""))
          (severity := (or (hash-get props "SEVERITY") "medium"))
          (languages := (map string-downcase (split-csv (or (hash-get props "LANGUAGES") ""))))
          (nl-triggers := (split-csv (or (hash-get props "NL_TRIGGERS") "")))
          (path-tokens := (map string-downcase (split-csv (or (hash-get props "PATH_TOKENS") ""))))
          (asp-lenses := (split-csv (or (hash-get props "ASP_LENSES") "")))
          (quint-model-id := (or (hash-get props "QUINT_MODEL_ID") ""))
          (quint-module := (or (hash-get props "QUINT_MODULE") ""))
          (quint-import-path := (or (hash-get props "QUINT_IMPORT_PATH") ""))
          (lean-module := (or (hash-get props "LEAN_MODULE") ""))
          (invariants := (let ((inv (split-csv (or (hash-get props "INVARIANTS") ""))))
                           (if (null? inv) '("safety") inv)))
          (oracle-profiles := (split-csv (or (hash-get props "ORACLE_PROFILE") "")))
          (guidance := (string-trim (string-join (reverse body-lines) " ")))))))

;;; Pure parser for declarative `.org` DE Engineering Library catalogs.
(def (parse-de-org-catalog raw-org)
  (if (or (not (non-empty-str? raw-org))
          (> (string-length raw-org) +max-de-org-catalog-bytes+))
    '()
    (let ((lines (split-lines raw-org))
          (entries '())
          (cur-title #f)
          (cur-props #f)
          (cur-body '())
          (in-props? #f))
      (def (flush!)
        (when (and cur-title cur-props)
          (let ((e (finalize-org-entry cur-title cur-props cur-body)))
            (when e (set! entries (cons e entries)))))
        (set! cur-title #f)
        (set! cur-props #f)
        (set! cur-body '())
        (set! in-props? #f))
      (for-each
       (lambda (line)
         (let ((trimmed (string-trim line)))
           (cond
            ((string-prefix? "* " trimmed)
             (flush!)
             (set! cur-title (string-trim (substring trimmed 2 (string-length trimmed))))
             (set! cur-props (make-hash-table))
             (set! cur-body '())
             (set! in-props? #f))
            ((and cur-title (string-ci=? trimmed ":PROPERTIES:"))
             (set! in-props? #t))
            ((and in-props? (string-ci=? trimmed ":END:"))
             (set! in-props? #f))
            (in-props?
             (let ((kv (parse-property-line trimmed)))
               (when kv (hash-put! cur-props (car kv) (cdr kv)))))
            ((and cur-title (non-empty-str? trimmed) (not (string-prefix? "#+" trimmed)))
             (set! cur-body (cons trimmed cur-body))))))
       lines)
      (flush!)
      (reverse entries))))

;;; ── Toggleable Subdomain Resolver ──────────────────────────────────────────
;;; Supports toggle specs:
;;;   "" / "auto"                       -> default-on core + all signal-matched modules
;;;   "all" / "*"                       -> force-enable ALL catalog subdomains (100% coverage)
;;;   "concurrency,adp-core"            -> explicit allowlist (only listed subdomains ON)
;;;   "+storage-durability,-memory-safety" -> delta over auto baseline
;;;   "all,-distributed-consensus"      -> all subdomains except explicitly removed ones
(def (normalize-toggle-tokens toggle-spec)
  (cond
   ((string? toggle-spec)
    (map string-downcase (split-csv toggle-spec)))
   ((list? toggle-spec)
    (append-map (lambda (x) (if (string? x) (map string-downcase (split-csv x)) '()))
                toggle-spec))
   (else '())))

(def (resolve-de-subdomain-toggles entries toggle-spec)
  (let* ((available
          (list-sort string<?
                     (delete-duplicates/hash
                      (filter non-empty-str? (map (lambda (e) (.ref e 'subdomain)) entries)))))
         (tokens (normalize-toggle-tokens toggle-spec))
         (norm-spec (if (null? tokens) "auto" (string-join tokens ",")))
         (has-all? (or (and (member "all" tokens) #t) (and (member "*" tokens) #t)))
         (has-none? (and (member "none" tokens) #t))
         (bare-pos '())
         (plus-subs '())
         (minus-subs '()))
    (for-each
     (lambda (tok)
       (cond
        ((or (equal? tok "") (equal? tok "auto") (equal? tok "all")
             (equal? tok "*") (equal? tok "none"))
         (void))
        ((string-prefix? "+" tok)
         (let ((s (string-trim (substring tok 1 (string-length tok)))))
           (when (non-empty-str? s) (set! plus-subs (cons s plus-subs)))))
        ((string-prefix? "-" tok)
         (let ((s (string-trim (substring tok 1 (string-length tok)))))
           (when (non-empty-str? s) (set! minus-subs (cons s minus-subs)))))
        (else
         (set! bare-pos (cons tok bare-pos)))))
     tokens)
    (let* ((removed (delete-duplicates/hash minus-subs))
           (added (delete-duplicates/hash plus-subs))
           (bare (delete-duplicates/hash bare-pos))
           (mode
            (cond
             (has-none? "none")
             (has-all? "all")
             ((pair? bare) "explicit")
             ((or (pair? added) (pair? removed)) "auto-delta")
             (else "auto")))
           (forced-on
            (cond
             (has-none? '())
             (has-all? (filter (lambda (s) (not (member s removed))) available))
             ((pair? bare)
              (filter (lambda (s) (not (member s removed)))
                      (delete-duplicates/hash (append bare added))))
             (else (filter (lambda (s) (not (member s removed))) added))))
           (explicit-disabled
            (cond
             (has-none? available)
             ((pair? bare)
              (filter (lambda (s) (not (member s forced-on))) available))
             (else removed))))
      (.o (toggle-spec := norm-spec)
          (mode := mode)
          (available-subdomains := available)
          (forced-on-subdomains := (list-sort string<? forced-on))
          (explicit-disabled-subdomains := (list-sort string<? explicit-disabled))))))

;;; Checks whether a named subdomain scanner (e.g., "concurrency" or "adp-core")
;;; is enabled under `toggle-spec` (even when no `.org` catalog was loaded).
(def (subdomain-active-for-scanner? toggle-spec subdomain-name)
  (let* ((target (string-downcase (or subdomain-name "")))
         (tokens (normalize-toggle-tokens toggle-spec)))
    (if (null? tokens)
      #t
      (let ((has-all? (or (and (member "all" tokens) #t) (and (member "*" tokens) #t)))
            (has-none? (and (member "none" tokens) #t))
            (bare-pos '())
            (plus-subs '())
            (minus-subs '()))
        (for-each
         (lambda (tok)
           (cond
            ((or (equal? tok "") (equal? tok "auto") (equal? tok "all")
                 (equal? tok "*") (equal? tok "none"))
             (void))
            ((string-prefix? "+" tok)
             (set! plus-subs (cons (string-trim (substring tok 1 (string-length tok))) plus-subs)))
            ((string-prefix? "-" tok)
             (set! minus-subs (cons (string-trim (substring tok 1 (string-length tok))) minus-subs)))
            (else
             (set! bare-pos (cons tok bare-pos)))))
         tokens)
        (cond
         (has-none? #f)
         ((member target minus-subs) #f)
         ((member target plus-subs) #t)
         (has-all? #t)
         ((pair? bare-pos) (and (member target bare-pos) #t))
         (else #t))))))

(def (path->languages path)
  (let ((p (string-downcase (or path ""))))
    (cond
     ((string-suffix? ".py" p) '("python"))
     ((string-suffix? ".rs" p) '("rust"))
     ((string-suffix? ".go" p) '("go"))
     ((or (string-suffix? ".c" p) (string-suffix? ".h" p)) '("c"))
     ((or (string-suffix? ".cc" p) (string-suffix? ".cpp" p)
          (string-suffix? ".cxx" p) (string-suffix? ".hpp" p)) '("cpp" "c"))
     ((or (string-suffix? ".ts" p) (string-suffix? ".tsx" p) (string-suffix? ".js" p)) '("ts"))
     ((or (string-suffix? ".ss" p) (string-suffix? ".scm" p)) '("scheme"))
     (else '()))))

(def (score-catalog-entry entry nl-corpus changed-paths open-edb-signals explicit-modules toggle-state)
  (let* ((mid (.ref entry 'module-id))
         (sub (.ref entry 'subdomain))
         (dtog (.ref entry 'default-toggle))
         (langs (.ref entry 'languages))
         (nl-trigs (.ref entry 'nl-triggers))
         (path-toks (.ref entry 'path-tokens))
         (lenses (.ref entry 'asp-lenses))
         (disabled-subs (opt-slot toggle-state 'explicit-disabled-subdomains '()))
         (forced-on-subs (opt-slot toggle-state 'forced-on-subdomains '()))
         (mode (opt-slot toggle-state 'mode "auto"))
         (score 0)
         (reasons '()))
    (if (member sub disabled-subs)
      #f
      (begin
        ;; 1. Explicit module ID match (highest weight: DAG / ADP / Concurrency scanner trigger)
        (when (member mid explicit-modules)
          (set! score (+ score 100))
          (set! reasons (cons (string-append "explicit:" mid) reasons)))
        ;; 2. Natural-language trigger matches (high weight — NL-driven activation)
        (let ((nl-hits (filter (lambda (t) (str-has-ci? nl-corpus t)) nl-trigs)))
          (when (pair? nl-hits)
            (set! score (+ score (* 20 (min 4 (length nl-hits)))))
            (set! reasons (cons (string-append "nl:" (string-join (filter non-empty-str? nl-hits) ",")) reasons))))
        ;; 3. Changed/focus path token matches
        (let ((path-hits
               (delete-duplicates/hash
                (append-map
                 (lambda (p)
                   (filter (lambda (tok) (str-has-ci? p tok)) path-toks))
                 changed-paths))))
          (when (pair? path-hits)
            (set! score (+ score (* 15 (min 4 (length path-hits)))))
            (set! reasons (cons (string-append "path:" (string-join path-hits ",")) reasons))))
        ;; 4. ASP Open-EDB lens matches
        (let ((asp-hits (filter (lambda (l) (member l open-edb-signals)) lenses)))
          (when (pair? asp-hits)
            (set! score (+ score (* 12 (min 4 (length asp-hits)))))
            (set! reasons (cons (string-append "asp:" (string-join asp-hits ",")) reasons))))
        ;; 5. Subdomain explicit toggle ON (`all`, explicit allowlist, or `+subdomain`)
        (when (member sub forced-on-subs)
          (set! score (+ score 10))
          (set! reasons (cons (string-append "toggle:" sub "=on") reasons)))
        ;; 6. Baseline `:DEFAULT_TOGGLE: on` activation in `auto` / `auto-delta` mode
        (when (and (equal? dtog "on")
                   (or (equal? mode "auto") (equal? mode "auto-delta")))
          (set! score (+ score 6))
          (set! reasons (cons (string-append "default:" sub "=on") reasons)))
        ;; 7. Source language affinity bonus (boosts matched entries or C/C++ memory lifecycle)
        (let* ((detected-langs (delete-duplicates/hash (append-map path->languages changed-paths)))
               (lang-hits (filter (lambda (lg) (member lg langs)) detected-langs)))
          (when (pair? lang-hits)
            (when (or (> score 0)
                      (and (or (member "c" lang-hits) (member "cpp" lang-hits))
                           (equal? mid "c-memory-lifecycle")))
              (set! score (+ score 8))
              (set! reasons (cons (string-append "lang:" (string-join lang-hits ",")) reasons)))))
        (if (> score 0)
          (list score entry (string-join (reverse reasons) "; "))
          #f)))))

;;; Returns list of `(score entry why-string)` sorted by descending score.
(def (match-de-org-catalog-entries
      entries nl-query changed-paths open-edb-signals explicit-modules
      (toggle-state #f))
  (let* ((eff-toggle (or toggle-state (resolve-de-subdomain-toggles entries "auto")))
         (nl-corpus
          (string-join
           (filter non-empty-str?
                   (append (list (or nl-query ""))
                           (if (list? open-edb-signals) open-edb-signals '())))
           " "))
         (scored
          (filter-map
           (lambda (e)
             (score-catalog-entry e nl-corpus
                                  (if (list? changed-paths) changed-paths '())
                                  (if (list? open-edb-signals) open-edb-signals '())
                                  (if (list? explicit-modules) explicit-modules '())
                                  eff-toggle))
           entries)))
    (list-sort (lambda (a b) (> (car a) (car b))) scored)))

(def (org-entry->formal-rec entry why-str rev-str)
  (.o (model-id := (if (non-empty-str? (.ref entry 'quint-model-id))
                     (.ref entry 'quint-model-id)
                     (.ref entry 'module-id)))
      (formal-kind := "quint")
      (mode := "dynamic-de-org-catalog")
      (library-package := (if (non-empty-str? rev-str)
                            (string-append "@deterministic-engineering/org-catalog@" rev-str)
                            "@deterministic-engineering/org-catalog"))
      (module-id := (.ref entry 'module-id))
      (why-matched := (string-append "DE .org [" (.ref entry 'subdomain) "] `"
                                     (.ref entry 'module-id) "` (" why-str "): " (.ref entry 'title)))
      (ephemeral-overlay-rule
       := (string-append "Use `// @quint-extends " (.ref entry 'quint-module)
                         "` + `// @countermodel` or Lean `" (.ref entry 'lean-module)
                         "`. Guidance: " (.ref entry 'guidance)))))

(def (org-entry->formal-library-entry entry)
  (.o (model-id := (if (non-empty-str? (.ref entry 'quint-model-id))
                     (.ref entry 'quint-model-id)
                     (.ref entry 'module-id)))
      (domain-module := (.ref entry 'module-id))
      (quint-module := (.ref entry 'quint-module))
      (quint-import-path := (.ref entry 'quint-import-path))
      (lean-module := (.ref entry 'lean-module))
      (invariants := (.ref entry 'invariants))
      (summary := (string-append "[" (.ref entry 'subdomain) "] "
                                 (.ref entry 'title) " — " (.ref entry 'guidance)))))

(def (take-at-most-list xs cap)
  (let loop ((rest xs) (n cap) (acc '()))
    (if (or (null? rest) (<= n 0))
      (reverse acc)
      (loop (cdr rest) (- n 1) (cons (car rest) acc)))))

;;; Dynamically merges Git-REV `.org` DE catalog matches onto `base-de-proj`
;;; honoring toggleable subdomain selection (`de-subdomains-spec`).
(def (merge-dynamic-de-org-projection
      base-de-proj
      catalog-org-text
      de-library-rev
      de-catalog-digest
      de-catalog-source
      nl-query
      changed-paths
      open-edb-signals
      explicit-modules
      (de-subdomains-spec "auto"))
  (let* ((entries (parse-de-org-catalog catalog-org-text))
         (toggle-state (resolve-de-subdomain-toggles entries de-subdomains-spec))
         (toggle-mode (.ref toggle-state 'mode))
         (avail-subs (.ref toggle-state 'available-subdomains))
         (matched (match-de-org-catalog-entries
                   entries nl-query changed-paths open-edb-signals explicit-modules toggle-state))
         ;; Unlimited (up to full catalog) when explicitly toggled (`all` / `explicit`),
         ;; generous 16-module cap in `auto` / `auto-delta` (no more 3-4 module bottleneck!).
         (active-cap (if (or (equal? toggle-mode "all") (equal? toggle-mode "explicit"))
                       (max 32 (length entries))
                       16))
         (top-matched (take-at-most-list matched active-cap))
         (dyn-mods (map (lambda (m) (.ref (cadr m) 'module-id)) top-matched))
         (enabled-subs
          (list-sort string<?
                     (delete-duplicates/hash
                      (map (lambda (m) (.ref (cadr m) 'subdomain)) top-matched))))
         (disabled-subs
          (list-sort string<?
                     (filter (lambda (s) (not (member s enabled-subs))) avail-subs)))
         (dyn-lenses (delete-duplicates/hash
                      (append-map (lambda (m) (.ref (cadr m) 'asp-lenses)) top-matched)))
         (dyn-recs (map (lambda (m) (org-entry->formal-rec (cadr m) (caddr m) de-library-rev))
                        top-matched))
         (dyn-lib (map (lambda (m) (org-entry->formal-library-entry (cadr m))) top-matched))
         (dyn-obs (map (lambda (m)
                         (let ((e (cadr m)))
                           (string-append "[" (.ref e 'subdomain) "/" (.ref e 'module-id) "] "
                                          (.ref e 'guidance)
                                          (if (pair? (.ref e 'oracle-profiles))
                                            (string-append " (Oracles: "
                                                           (string-join (.ref e 'oracle-profiles) ", ")
                                                           ")")
                                            ""))))
                       top-matched))
         (base-mode (opt-slot base-de-proj 'activation-mode "signal-inferred-fallback"))
         (base-explicit? (opt-slot base-de-proj 'explicit-selection? #f))
         (has-dyn? (pair? top-matched))
         (eff-mode (cond
                    ((equal? toggle-mode "all") "dynamic-org-catalog-all-subdomains")
                    ((equal? toggle-mode "explicit") "dynamic-org-catalog-explicit-subdomains")
                    ((and base-explicit? has-dyn?) "yuanxu-plus-dynamic-org-catalog")
                    (has-dyn? "dynamic-org-catalog")
                    (else base-mode)))
         (base-mods (opt-slot base-de-proj 'enabled-modules '()))
         (merged-mods
          (if (and has-dyn?
                   (not base-explicit?)
                   (equal? base-mods '("mvcc-ssi-write-skew")))
            dyn-mods
            (delete-duplicates/hash (append dyn-mods base-mods))))
         (merged-lenses
          (delete-duplicates/hash
           (append dyn-lenses (opt-slot base-de-proj 'required-asp-lenses '()))))
         (merged-recs
          (if (and has-dyn? (not base-explicit?) (equal? base-mods '("mvcc-ssi-write-skew")))
            dyn-recs
            (append dyn-recs (opt-slot base-de-proj 'recommended-formal-models '()))))
         (merged-lib
          (append dyn-lib (opt-slot base-de-proj 'formal-library-entries '())))
         (merged-obs
          (delete-duplicates/hash
           (append dyn-obs (opt-slot base-de-proj 'adversarial-obligations '())))))
    (.o (:: @ base-de-proj)
        (activation-mode := eff-mode)
        (enabled-modules := merged-mods)
        (required-asp-lenses := merged-lenses)
        (recommended-formal-models := merged-recs)
        (formal-library-entries := merged-lib)
        (adversarial-obligations := merged-obs)
        (de-library-rev := (or de-library-rev ""))
        (de-catalog-digest := (or de-catalog-digest ""))
        (de-catalog-source := (or de-catalog-source ""))
        (de-catalog-entry-count := (length entries))
        (de-dynamic-matched-modules := dyn-mods)
        (subdomain-toggle-spec := (.ref toggle-state 'toggle-spec))
        (available-subdomains := avail-subs)
        (enabled-subdomains := enabled-subs)
        (disabled-subdomains := disabled-subs))))
