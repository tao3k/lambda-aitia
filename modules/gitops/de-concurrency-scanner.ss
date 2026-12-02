;;; -*- Gerbil -*-
;;; SPDX-FileCopyrightText: 2026 tao3k team and Contributors
;;; SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

;;; Pure Scheme Deep Concurrency Subdomain Scanner (`concurrency` subdomain).
;;;
;;; Performs lexer-backed, multi-line lexical-block and indentation-aware
;;; static analysis over bounded production source samples to detect 8 real
;;; production concurrency defect classes:
;;;   1. CONC-P2-LOCK-ACROSS-AWAIT       (Rust sync Mutex/RwLock guard held across `.await`)
;;;   2. CONC-P2-BLOCKING-IN-ASYNC       (Rust/Python blocking sleep/FS/HTTP inside `async`)
;;;   3. CONC-P2-POISONED-LOCK-SWALLOW   (Rust `if let Ok(...) = lock()` / `.lock().ok()`)
;;;   4. CONC-P2-RELAXED-ATOMIC-SYNC     (Rust `Ordering::Relaxed` on sync/state atomics)
;;;   5. CONC-P2-TOCTOU-LOCK-UPGRADE     (Rust `.read()` -> `.write()` / Python `if` across `await`)
;;;   6. CONC-P2-DETACHED-TASK-NO-HANDLE (Rust/Python/Go unowned fire-and-forget tasks)
;;;   7. CONC-P2-SELECT-CANCEL-UNSAFE    (Rust cancel-unsafe futures inside `tokio::select!`)
;;;   8. CONC-P2-PY-LOCK-MISUSE          (Python sync lock in `async def` or raw `.acquire()`)
;;;
;;; Zero I/O, zero `eval`, purely functional over pre-stripped code vectors.

(import (only-in :clan/poo/object .o)
        (only-in :gerbil/core string-contains string-prefix?)
        (only-in :std/string/misc string-trim))

(export scan-file-concurrency-hotspots)

(def (non-empty-str? v)
  (and (string? v) (> (string-length v) 0)))

(def (str-has? hay needle)
  (and (non-empty-str? hay)
       (non-empty-str? needle)
       (if (string-contains hay needle) #t #f)))

(def (str-has-ci? hay needle)
  (and (non-empty-str? hay)
       (non-empty-str? needle)
       (if (string-contains (string-downcase hay) (string-downcase needle)) #t #f)))

(def (str-has-any? hay needles)
  (let loop ((xs needles))
    (cond
     ((null? xs) #f)
     ((str-has? hay (car xs)) #t)
     (else (loop (cdr xs))))))

(def (str-has-any-ci? hay needles)
  (let loop ((xs needles))
    (cond
     ((null? xs) #f)
     ((str-has-ci? hay (car xs)) #t)
     (else (loop (cdr xs))))))

(def (take-chars str n)
  (if (<= (string-length str) n) str (substring str 0 n)))

(def (count-char str ch)
  (let ((len (string-length str)))
    (let loop ((i 0) (cnt 0))
      (if (>= i len)
        cnt
        (loop (+ i 1) (if (char=? (string-ref str i) ch) (+ cnt 1) cnt))))))

(def (brace-delta code)
  (- (count-char code #\{) (count-char code #\})))

(def (leading-spaces raw)
  (let ((len (string-length raw)))
    (let loop ((i 0) (sp 0))
      (if (>= i len)
        sp
        (let ((c (string-ref raw i)))
          (cond
           ((char=? c #\space) (loop (+ i 1) (+ sp 1)))
           ((char=? c #\tab) (loop (+ i 1) (+ sp 4)))
           (else sp)))))))

(def (rust-fn-boundary? code)
  (or (string-prefix? "fn " code)
      (string-prefix? "pub fn " code)
      (string-prefix? "pub(crate) fn " code)
      (string-prefix? "pub(super) fn " code)
      (string-prefix? "async fn " code)
      (string-prefix? "pub async fn " code)
      (string-prefix? "pub(crate) async fn " code)
      (string-prefix? "pub(super) async fn " code)
      (string-prefix? "unsafe fn " code)
      (string-prefix? "pub unsafe fn " code)))

(def (rust-async-opener? code)
  (or (str-has? code "async fn ")
      (str-has? code "async move {")
      (str-has? code "async {")))

(def (rust-sync-lock-bind? code)
  ;; Matches `let [mut] guard = ...lock()` / `.read()` / `.write()` WITHOUT `.await`
  ;; (`.lock().await` is an async Tokio lock; sync locks lack `.await`) AND without
  ;; immediate temporary-guard consumption (`.clone()`, `.cloned()`, `.len()`, etc.).
  (and (string-prefix? "let " code)
       (str-has-any? code '(".lock()" ".read()" ".write()"))
       (not (str-has? code ".await"))
       (not (str-has? code "tokio::sync"))
       (not (str-has-any? code '(".clone()" ".cloned()" ".copied()"
                                 ".to_owned()" ".to_string()"
                                 ".len()" ".is_empty()"
                                 ".contains(" ".contains_key(")))))

(def (rust-sync-atomic-line? code)
  (and (str-has? code "Ordering::Relaxed")
       (str-has-any? code '(".store(" ".compare_exchange(" ".compare_exchange_weak(" ".swap("))
       (str-has-any-ci? code '("closed" "shutdown" "ready" "published" "initialized"
                               "epoch" "generation" "waker" "parked" "notified"
                               "locked" "is_locked" "state"))
       (not (str-has-any-ci? code '("count" "metric" "stat" "bytes" "total" "next_id" "num_")))))

(def (rust-detached-spawn? code prev-code)
  (and (or (string-prefix? "tokio::spawn(" code)
           (string-prefix? "tokio::task::spawn(" code)
           (string-prefix? "std::thread::spawn(" code))
       (not (str-has-any? prev-code '("=" "return" "push(" "(")))))

(def (mk-conc-hotspot path line lang rule-id severity de-module excerpt in-focus?)
  (.o (kind := 'lambda-aitia.adp-hotspot.v1)
      (path := path)
      (line := line)
      (language := lang)
      (rule-id := rule-id)
      (pathology := "P2-misplaced")
      (severity := severity)
      (de-module := de-module)
      (excerpt := (take-chars (string-trim excerpt) 120))
      (in-focus? := in-focus?)))

(def (rust-test-attr? code)
  (or (str-has? code "#[cfg(test)]")
      (str-has? code "#[test]")
      (str-has? code "#[tokio::test")
      (str-has? code "#[async_std::test")))

;;; ── Rust Deep Concurrency Analysis ─────────────────────────────────────────
(def (scan-rust-concurrency path raw-vec stripped-vec in-focus?)
  (let ((n (vector-length stripped-vec))
        (depth 0)
        (async-depth #f)     ;; brace depth at which enclosing async fn/block began
        (select-depth #f)    ;; brace depth at which enclosing `select! {` began
        (spawn-blocking-depth #f)
        (test-pending? #f)   ;; saw `#[cfg(test)]` / `#[test]` / `#[tokio::test]`
        (test-depth #f)      ;; brace depth of inline test module/fn to skip
        (hits '()))
    (def (emit! idx rid sev mod)
      (set! hits
            (cons (mk-conc-hotspot path (+ idx 1) "rust" rid sev mod
                                   (vector-ref raw-vec idx) in-focus?)
                  hits)))
    (let loop ((i 0))
      (when (< i n)
        (let* ((code (string-trim (vector-ref stripped-vec i)))
               (prev-code (if (> i 0) (string-trim (vector-ref stripped-vec (- i 1))) ""))
               (opens (count-char code #\{))
               (closes (count-char code #\})))
          ;; Track inline Rust `#[cfg(test)]` / `#[test]` / `#[tokio::test]` scopes
          (when (and (not test-depth) (rust-test-attr? code))
            (set! test-pending? #t))
          (when (and test-pending? (> opens 0))
            (set! test-depth depth)
            (set! test-pending? #f))
          ;; Enter async / select / spawn_blocking lexical scopes
          (when (and (not test-depth) (not async-depth) (rust-async-opener? code))
            (set! async-depth depth))
          (when (and (not test-depth) (not select-depth)
                     (or (str-has? code "tokio::select!")
                         (str-has? code "select! {")
                         (equal? code "select!{")))
            (set! select-depth depth))
          (when (and (not test-depth) (not spawn-blocking-depth) (str-has? code "spawn_blocking("))
            (set! spawn-blocking-depth depth))

          (let ((in-test? (and test-depth (>= depth test-depth)))
                (in-async? (and async-depth (>= depth async-depth)))
                (in-select? (and select-depth (>= depth select-depth)))
                (in-blocking-pool? (and spawn-blocking-depth (>= depth spawn-blocking-depth))))

            (when (not in-test?)
              ;; Rule 1: CONC-P2-LOCK-ACROSS-AWAIT
              (when (and in-async? (not in-blocking-pool?) (rust-sync-lock-bind? code))
                (let flook ((j (+ i 1)) (rel 0) (found #f))
                  (when (and (not found) (< j n) (<= j (+ i 16)) (>= rel 0))
                    (let* ((c2 (string-trim (vector-ref stripped-vec j)))
                           (d2 (brace-delta c2)))
                      (cond
                       ((rust-fn-boundary? c2) (void))
                       ((and (= rel 0) (str-has? c2 "drop(")) (void))
                       ((str-has? c2 ".await")
                        (emit! i "CONC-P2-LOCK-ACROSS-AWAIT" "critical"
                               "async-cancellation-and-backpressure"))
                       (else (flook (+ j 1) (+ rel d2) #f)))))))

              ;; Rule 2: CONC-P2-BLOCKING-IN-ASYNC
              (when (and in-async? (not in-blocking-pool?)
                         (not (rust-fn-boundary? code))
                         (str-has-any? code '("std::thread::sleep("
                                              "std::fs::read("
                                              "std::fs::write("
                                              "std::fs::read_to_string("
                                              "std::process::Command::new(")))
                (emit! i "CONC-P2-BLOCKING-IN-ASYNC" "high"
                       "async-cancellation-and-backpressure"))

              ;; Rule 3: CONC-P2-POISONED-LOCK-SWALLOW
              (when (or (and (str-has? code "if let Ok(")
                             (str-has-any? code '(".lock()" ".write()" ".read()")))
                        (str-has-any? code '(".lock().ok()" ".write().ok()" ".read().ok()")))
                (emit! i "CONC-P2-POISONED-LOCK-SWALLOW" "high"
                       "state-machine-concurrency-toctou"))

              ;; Rule 4: CONC-P2-RELAXED-ATOMIC-SYNC
              (when (rust-sync-atomic-line? code)
                (emit! i "CONC-P2-RELAXED-ATOMIC-SYNC" "high"
                       "parallel-epoch-and-hazard-reclamation"))

              ;; Rule 5: CONC-P2-TOCTOU-LOCK-UPGRADE (`.read()` -> `.write()` in same block)
              (when (and (not (rust-fn-boundary? code))
                         (str-has? code ".read()")
                         (not (str-has? code ".write()")))
                (let wlook ((j (+ i 1)) (rel 0) (found #f))
                  (when (and (not found) (< j n) (<= j (+ i 10)) (>= rel 0))
                    (let* ((c2 (string-trim (vector-ref stripped-vec j)))
                           (d2 (brace-delta c2)))
                      (cond
                       ((rust-fn-boundary? c2) (void))
                       ((str-has? c2 ".write()")
                        (emit! i "CONC-P2-TOCTOU-LOCK-UPGRADE" "high"
                               "state-machine-concurrency-toctou"))
                       (else (wlook (+ j 1) (+ rel d2) #f)))))))

              ;; Rule 6: CONC-P2-DETACHED-TASK-NO-HANDLE
              (when (rust-detached-spawn? code prev-code)
                (emit! i "CONC-P2-DETACHED-TASK-NO-HANDLE" "high"
                       "concurrency-task-pool-cancellation"))

              ;; Rule 7: CONC-P2-SELECT-CANCEL-UNSAFE
              (when (and in-select?
                         (str-has-any? code '("read_to_end("
                                              "read_to_string("
                                              "read_exact("
                                              "write_all("
                                              ".flush().await"
                                              ".read_line(")))
                (emit! i "CONC-P2-SELECT-CANCEL-UNSAFE" "critical"
                       "async-cancellation-and-backpressure"))))

          ;; Update brace depth & exit closed scopes
          (set! depth (max 0 (+ depth (- opens closes))))
          (when (and test-depth (<= depth test-depth) (> closes 0))
            (set! test-depth #f))
          (when (and async-depth (<= depth async-depth) (> closes 0))
            (set! async-depth #f))
          (when (and select-depth (<= depth select-depth) (> closes 0))
            (set! select-depth #f))
          (when (and spawn-blocking-depth (<= depth spawn-blocking-depth) (> closes 0))
            (set! spawn-blocking-depth #f)))
        (loop (+ i 1))))
    (reverse hits)))

;;; ── Python Deep Concurrency Analysis ───────────────────────────────────────
(def (scan-python-concurrency path raw-vec stripped-vec in-focus?)
  (let ((n (vector-length stripped-vec))
        (async-indent #f)
        (hits '()))
    (def (emit! idx rid sev mod)
      (set! hits
            (cons (mk-conc-hotspot path (+ idx 1) "python" rid sev mod
                                   (vector-ref raw-vec idx) in-focus?)
                  hits)))
    (let loop ((i 0))
      (when (< i n)
        (let* ((raw (vector-ref raw-vec i))
               (code (string-trim (vector-ref stripped-vec i)))
               (ind (leading-spaces raw)))
          (when (non-empty-str? code)
            ;; Close async def scope on dedent to or below `async def` indent
            (when (and async-indent (<= ind async-indent)
                       (not (string-prefix? "async def " code)))
              (set! async-indent #f))
            (when (string-prefix? "async def " code)
              (set! async-indent ind))

            (let ((in-async? (and async-indent (> ind async-indent))))
              ;; Rule 2 (Python): Blocking I/O or sleep inside `async def`
              (when (and in-async?
                         (str-has-any? code '("time.sleep("
                                              "requests.get("
                                              "requests.post("
                                              "requests.put("
                                              "requests.request("
                                              "subprocess.run("
                                              "subprocess.check_output(")))
                (emit! i "CONC-P2-BLOCKING-IN-ASYNC" "high"
                       "async-cancellation-and-backpressure"))

              ;; Rule 5 (Python): Check-then-act on `self.*` across an `await` suspension point
              (when (and in-async?
                         (string-prefix? "if " code)
                         (str-has-any? code '(" in self." " not in self.")))
                (let alook ((j (+ i 1)) (saw-await? #f) (found #f))
                  (when (and (not found) (< j n) (<= j (+ i 8)))
                    (let* ((raw2 (vector-ref raw-vec j))
                           (c2 (string-trim (vector-ref stripped-vec j)))
                           (ind2 (leading-spaces raw2)))
                      (cond
                       ((not (non-empty-str? c2)) (alook (+ j 1) saw-await? #f))
                       ((<= ind2 ind) (void))
                       ((and saw-await?
                             (or (and (str-has? c2 "self.") (str-has? c2 "[") (str-has? c2 "="))
                                 (str-has? c2 "del self.")))
                        (emit! i "CONC-P2-TOCTOU-LOCK-UPGRADE" "high"
                               "state-machine-concurrency-toctou"))
                       ((str-has? c2 "await ")
                        (alook (+ j 1) #t #f))
                       (else (alook (+ j 1) saw-await? #f)))))))

              ;; Rule 6 (Python): Unreferenced `asyncio.create_task(` / `loop.create_task(`
              (when (or (string-prefix? "asyncio.create_task(" code)
                        (string-prefix? "loop.create_task(" code))
                (emit! i "CONC-P2-DETACHED-TASK-NO-HANDLE" "high"
                       "concurrency-task-pool-cancellation"))

              ;; Rule 8 (Python): Sync lock (`with *_lock:`) inside `async def`, or raw `.acquire()` without `finally:`
              (when (and in-async?
                         (string-prefix? "with " code)
                         (not (string-prefix? "async with " code))
                         (str-has-any-ci? code '("_lock" ".lock" "mutex")))
                (emit! i "CONC-P2-PY-LOCK-MISUSE" "high"
                       "concurrency-singleflight-cancellation"))
              (when (and (str-has? code ".acquire(")
                         (not (string-prefix? "def " code))
                         (not (string-prefix? "async def " code)))
                (let flook ((j (+ i 1)) (has-finally? #f))
                  (cond
                   (has-finally? (void))
                   ((or (>= j n) (> j (+ i 12)))
                    (emit! i "CONC-P2-PY-LOCK-MISUSE" "high"
                           "concurrency-singleflight-cancellation"))
                   (else
                    (let ((c2 (string-trim (vector-ref stripped-vec j))))
                      (flook (+ j 1) (str-has-any? c2 '("finally:" ".release()")))))))))))
        (loop (+ i 1))))
    (reverse hits)))

;;; ── Go Deep Concurrency Analysis ───────────────────────────────────────────
(def (scan-go-concurrency path raw-vec stripped-vec in-focus?)
  (let ((n (vector-length stripped-vec))
        (hits '()))
    (def (emit! idx rid sev mod)
      (set! hits
            (cons (mk-conc-hotspot path (+ idx 1) "go" rid sev mod
                                   (vector-ref raw-vec idx) in-focus?)
                  hits)))
    (let loop ((i 0))
      (when (< i n)
        (let ((code (string-trim (vector-ref stripped-vec i))))
          ;; Rule 6 (Go): Unmanaged `go func(` without nearby WaitGroup / errgroup
          (when (string-prefix? "go func(" code)
            (let blook ((k (max 0 (- i 12))) (managed? #f))
              (cond
               (managed? (void))
               ((>= k i)
                (emit! i "CONC-P2-DETACHED-TASK-NO-HANDLE" "high"
                       "concurrency-task-pool-cancellation"))
               (else
                (let ((ck (vector-ref stripped-vec k)))
                  (blook (+ k 1)
                         (str-has-any? ck '(".Add(" "WaitGroup" "errgroup" "g.Go("))))))))
          ;; Rule 5 (Go): RLock followed by Lock in same small window (upgrade deadlock/TOCTOU)
          (when (str-has? code ".RLock()")
            (let wlook ((j (+ i 1)) (found #f))
              (when (and (not found) (< j n) (<= j (+ i 12)))
                (let ((c2 (string-trim (vector-ref stripped-vec j))))
                  (cond
                   ((string-prefix? "func " c2) (void))
                   ((and (str-has? c2 ".Lock()") (not (str-has? c2 ".RLock()")))
                    (emit! i "CONC-P2-TOCTOU-LOCK-UPGRADE" "high"
                           "state-machine-concurrency-toctou"))
                   (else (wlook (+ j 1) #f))))))))
        (loop (+ i 1))))
    (reverse hits)))

;;; Main entry point called by `repo-adp-metrics.ss` when `concurrency` subdomain is ON.
(def (scan-file-concurrency-hotspots path lang raw-vec stripped-vec in-focus?)
  (cond
   ((equal? lang "rust") (scan-rust-concurrency path raw-vec stripped-vec in-focus?))
   ((equal? lang "python") (scan-python-concurrency path raw-vec stripped-vec in-focus?))
   ((equal? lang "go") (scan-go-concurrency path raw-vec stripped-vec in-focus?))
   (else '())))
