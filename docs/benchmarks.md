# Benchmarks

The harness in `examples/bench` measures the relative cost of Alloy's layers against a plain hyper server, across server stacks, workloads, and transports. It writes one machine-readable JSON line per run, so that regression budgets are computed from committed raw data.

Recorded evidence includes historical shared-machine measurements from 2026-09-26 (see [Results](#results-2026-09-26-previous-harness)) and [bounded shared hosted preparation from 2026-10-04](#hosted-evidence-2026-10-04). Neither supplies capacity numbers or a dedicated baseline. Regression budgets were committed for the runner CPU model the [calibration of 2026-10-31](#calibration-2026-10-31) qualified, but since the owner closed [#15](https://github.com/ferrum-edge/ferrum-alloy/issues/15) as not planned on 2026-11-04 they are **diagnostic only**: the [regression gate](#regression-gate) runs only on manual dispatch, and no result from a shared runner is an acceptance control. The [hosted qualification workflow](#hosted-qualification-preparation) checks evidence completeness and collects experimental profiles and comparisons, including exports to a real, pinned Collector. The [infrastructure qualification of 2026-10-29](#infrastructure-qualification-2026-10-29) found no isolated environment for the dedicated-host criteria in [#15](https://github.com/ferrum-edge/ferrum-alloy/issues/15); on 2026-10-31 the owner replaced them with the shared-runner policy of the [regression gate](#regression-gate), and on 2026-11-04 closed #15 as not planned, because budgets need an isolated host and none is planned.

## The matrix

A run measures one *cell*: one scenario, one workload, and one transport.

| Scenario | Server |
|---|---|
| `plain` | hyper-util's automatic HTTP/1.1 + HTTP/2 connection builder (what `axum::serve` uses) serving the same router, with `TCP_NODELAY` as Alloy sets it, and rustls for TLS. No Alloy. |
| `alloy` | `AlloyApp` defaults (Alloy's server loop, limits, admission, request id, route labels, metrics, telemetry layer); subscriber with no layers |
| `alloy-logs` | As `alloy`, with Alloy's JSON log layer at `info` writing to a sink. The historical 2026-09-26 results predate that layer and used tracing-subscriber's JSON `fmt` layer instead; the hosted 2026-10-04 sample uses the typed layer. |
| `alloy-logs-fmt` | As `alloy-logs`, formatted by tracing-subscriber's JSON `fmt` layer with the same line layout. The before of [logging cost on hosted runners](#logging-cost-on-hosted-runners-2026-10-31). |
| `alloy-diagnostics` | Authorized diagnostic mode: as `alloy`, with a `DiagnosticsAuthorizer` installed and every request tagged with a tenant, so each request's evidence is retained in the bounded ring (default bounds, so steady-state runs evict on every request). The management router is built but not served, and retrieval itself is not measured. Added with diagnostic retrieval (#13); first measured in the [calibration](#calibration-2026-10-31). |
| `otel-sampled` | OpenTelemetry bridge, sampling ratio 1.0, exporter that discards batches in process |
| `otel-unsampled` | OpenTelemetry bridge, sampling ratio 0.0 |
| `otel-unreachable` | Sampling ratio 1.0, OTLP/HTTP to a closed port (200 ms timeout, no retries) |
| `otel-collector` | Sampling ratio 1.0, OTLP/HTTP to a healthy collector: by default an in-process stub that answers every export with `200 OK` without decoding it, or a real Collector given with `--collector-endpoint` |

| Workload | Request and response |
|---|---|
| `small` | `GET /small`: a 52-byte JSON object (`{"id":42,"name":"tea","quantity":2,"tags":["a","b"]}`, `content-type: application/json`), served from a static string, so the handler builds and serializes no JSON value per request. Both stacks share the router and serve the same bytes. Before #197 the handler built a `serde_json::Value` and serialized it on every request; the bytes and the content type are unchanged, but results from before and after that change are not comparable. |
| `large` | `GET /large`: 64 KiB with a known length |
| `stream` | `GET /stream`: 64 frames of 1 KiB with no known length (chunked on HTTP/1.1), so every frame passes through the body wrappers |
| `cancel` | `GET /stream-long` (4,096 frames of 1 KiB); the client drops the response after the first nonempty incoming data frame, which may be a partial application chunk. On HTTP/1.1 that closes the connection (with a reset, as an aborting client's would, instead of leaving it in `TIME_WAIT`), so every request pays for a new connection; on HTTP/2 it resets the stream, with reuse subject to reset retention and protocol guards. |

| Transport | Protocol |
|---|---|
| `h1` | HTTP/1.1 over TCP, keep-alive |
| `h2c` | HTTP/2 with prior knowledge over TCP |
| `h1-tls`, `h2-tls` | HTTP/1.1 or HTTP/2 (by ALPN) over TLS |
| `h1-mtls`, `h2-mtls` | As above, with a client certificate the server requires and verifies |

TLS uses a throwaway CA, server certificate, and client certificate generated for every run.

Not in the matrix yet:

- **Behind Ferrum Edge.** `examples/edge-observability` runs Alloy behind Edge for correctness; the harness does not measure it.
- **A real Collector by default.** The stub measures OTLP encoding and export over HTTP, not a Collector's processing. Pass `--collector-endpoint` to export to a real one.

## Running it

The commands below describe the harness interface for a GitHub-hosted CI step. Qualification, profiling, formatting, builds, and tests for this work run only in hosted CI. The automated workflow builds the release binary once before collecting evidence:

```bash
cargo build --release -p example-bench

# One cell, one JSON line on stdout.
target/release/alloy-bench run --scenario alloy --workload small --transport h2c

# Every cell, 5 interleaved repetitions, appended to a hosted artifact.
target/release/alloy-bench matrix --reps 5 --label "shared hosted experimental" \
  --out "$RUNNER_TEMP/full-matrix.jsonl"

# A subset; --dry-run prints the order and a lower bound on the duration.
target/release/alloy-bench matrix --scenarios plain,alloy,otel-collector \
  --workloads small,stream --transports h1,h2c,h1-mtls --dry-run

# Each cell's ratios to plain, from one or more result files.
target/release/alloy-bench compare "$RUNNER_TEMP/full-matrix.jsonl"
```

Options for `run` and `matrix`:

| Option | Default | Meaning |
|---|---|---|
| `--seconds N` | 5 | Measurement window |
| `--warmup N` | 1 | Load before the window starts; not counted |
| `--concurrency N` | 32 | Requests in flight: one connection each on HTTP/1.1 |
| `--streams N` | 8 | Streams per HTTP/2 connection, so HTTP/2 uses `concurrency / streams` connections; `concurrency` must be a multiple |
| `--alloc-counting` | off | Count allocations; see below |
| `--label TEXT` | none | Recorded as `environment.label`; use it for the host and commit |
| `--run-id ID` | random | Recorded as `run_id`. `matrix` generates one (a version 4 UUID) and passes it to every run, so the lines of one matrix share it |
| `--collector-endpoint URL` | stub | OTLP/HTTP traces URL for `otel-collector` |
| `--inject-service-ns N` | 0 | Busy-wait N ns on the serving thread before every request reaches the router, in every scenario but `plain`: the regression gate's [synthetic regression](#deriving-budgets). Never set it for a measurement |

`matrix` takes `--scenarios`, `--workloads`, and `--transports` (each `all` or a comma-separated list, default `all`), `--reps` (default 5), and `--out` (default stdout). `Scenario::ALL` lists nine scenarios: the full matrix has 9 × 4 × 6 = 216 cells and 1,080 runs at five repetitions. The default 1-second warm-up plus 5-second window therefore takes **at least 108 minutes**, excluding process startup, connection preparation, draining, probes, and teardown.

How a run is made:

- **Process.** Server and client run in one process, on separate 4-worker Tokio runtimes, over loopback. `matrix` starts a fresh process for every run, because a process installs one global subscriber and a fresh heap keeps runs independent.
- **Ordering.** Every repetition runs every cell exactly once, in its own seeded shuffle: a Fisher-Yates shuffle driven by SplitMix64, seeded from the fixed seed `0xa1107be4c4ed0197`, the repetition, and an attempt number. A repetition tries up to 64 shuffles and keeps the first that repeats the fewest ordered pairs of neighbors (one cell running right after another) from the previous repetition, then from all earlier repetitions; it stops at the first shuffle that repeats none. So a slow cell does not slow the same next cell in every repetition, and cells change position. The order depends only on the requested cells and `--reps`: `--dry-run` prints exactly what a run with the same lists executes, and both print the method and seed on stderr. Result lines do not record a run's position in its repetition; reconstruct it with `--dry-run` and the same lists. Before #197 each repetition rotated the previous order by one cell, so neighbors stayed the same. Shuffling reduces, but does not remove, the effect of drift within a run, and it is not a measured noise floor.
- **Load.** The client is closed-loop: each worker sends its next request when the previous one finishes. Before the requested warm-up starts, every worker completes one exchange of the selected workload (including reading the first data frame and dropping the response for `cancel`). This preparation proves that the worker, connection, and server can serve the workload; a bound listener or an H2 dispatcher reporting `ready` alone does not. Preparation failures fail the run. Preparation requests, bytes, and latencies are excluded from measurement; `connects` still includes every connection opened, including the replacements after HTTP/1.1 preparation cancellations.
- **Window.** After the requested warm-up duration, workers stop starting warm-up requests and finish their in-flight exchanges, including reading the first frame and dropping the response for `cancel`. Every worker then parks between requests with a usable connection (reconnecting after HTTP/1.1 cancellation). Only once all workers have reached this boundary does the coordinator take the baseline probe and release the requested measurement window. Worker termination during preparation, warm-up, or boundary admission fails the run with its cause; remaining workers are aborted and joined before returning. Draining and reconnecting are outside the window; they do not extend its duration. Only requests that start and finish inside the window count. Throughput is those requests divided by the window.

## Result format

Each run prints one JSON object on one line. The format is versioned by `schema` (currently `alloy-bench/1`); fields may be added within a version, but a field that changes meaning or is removed bumps it. Unknown values are `null`, never zero.

`alloy-bench/1` has a committed baseline: the [2026-10-31 calibration](#calibration-2026-10-31) and the budgets derived from it. A change to what a scenario, workload, or transport measures is therefore a change in meaning: bump the schema, or recalibrate and commit new budgets in the same change, and never compare lines across it. Before that baseline, `alloy-logs` changed meaning within the version when it moved to Alloy's `JsonLayer`; lines from before that change are not comparable with later ones. `alloy-logs-fmt` measures tracing-subscriber's JSON formatter for comparison.

| Field | Meaning |
|---|---|
| `schema`, `rep` | Format version; repetition index (set by `matrix`, else `null`) |
| `run_id` | Identifier of the invocation: every line of one `matrix` shares it, and a lone `run` gets its own |
| `commit` | `GITHUB_SHA` when it is set (GitHub Actions), else `null`; for local runs, put the commit in `--label` |
| `scenario`, `workload`, `transport` | The cell |
| `protocol`, `tls`, `mtls` | `http/1.1` or `h2`, and transport security |
| `concurrency`, `connections`, `streams_per_connection` | Offered load |
| `server_threads`, `client_threads` | Tokio worker threads of each runtime |
| `warmup_seconds`, `seconds` | Warm-up and measurement window |
| `alloc_counting` | Whether allocations were counted; see below |
| `injected_service_ns` | The run's `--inject-service-ns` setting, never applied to `plain` (0 for every measurement) |
| `requests`, `errors` | Requests completed in the window, and failed ones |
| `error_samples` | The messages and available error source chains of the first 5 client errors of the run (including failed reconnections), so a failing run says why; empty when `errors` is 0 |
| `connects` | Connections opened during the whole run, including warm-up and the initial ones |
| `body_bytes` | Response body bytes read in the window |
| `requests_per_second` | `requests / seconds` |
| `latency_us` | `p50`, `p90`, `p99`, `p999`, `max` of request latency in µs, from sending the request to reading the whole body (for `cancel`, the first data frame); nearest-rank, so `pN` is the value at 1-based rank ⌈N/100 × requests⌉ |
| `cpu` | On-CPU time in the window by thread role (`service_ns`, `client_ns`, `collector_ns`) and per request (`service_us_per_request`, `client_us_per_request`) |
| `memory` | `peak_rss_bytes` and `rss_bytes` of the whole process at the end of the run (`scope: "process"`) |
| `allocations` | With `--alloc-counting`: allocation `calls` and `bytes` in the window, in total and per request, for each role |
| `otel` | OpenTelemetry scenarios: `spans_exported` and `spans_lost` by reason in the window; `spans_queued_at_start` and `spans_queued_at_end`, the spans the exporter's queue held when the window started and ended, and `spans_queued_bytes_at_end`, its estimate of their bytes; for the stub collector, `collector_requests` and `collector_bytes` it received. Other scenarios have no pipeline, so `otel` is `null` and no queue is reported |
| `environment` | `label`, `os`, `arch`, `cpus`, `cpu_model`, `cpu_governor`, `kernel`, `load1_start`, `debug_build`, `bench_version`, `started_unix_seconds` |

What these measure, and what they do not:

- **Thread roles.** Client threads (`bench-client`) and collector threads (`bench-collector`) are named; every other thread is the service's, including the OpenTelemetry export thread and the main thread's idle time. `service_us_per_request` is therefore the cost of serving a request, exporting its span, and running the process around it.
- **CPU time** comes from `/proc/self/task/*/schedstat`, so it is Linux only; elsewhere `cpu` is `null`. It is summed per thread between the start and the end of the window. A thread that exits inside the window is missing, so the value is a lower bound.
- **Memory** comes from `/proc/self/status` (Linux only). It covers the whole process, client included, and the peak includes the warm-up. Compare it between cells, not as the service's footprint.
- **Allocations** are counted by a global allocator in the benchmark binary only, attributed to the role of the allocating thread. Counting adds shared atomic operations to every allocation, which lowers throughput, so it is off by default and **a counting run's throughput and latency must not be compared with a non-counting run's**. Measure allocations in a separate pass.
- **Span loss** is read from Alloy's own counters (`ferrum_alloy_telemetry_spans_lost_total`, `..._spans_exported_total`). Spans still queued when the window ends are in neither count; `spans_queued_at_end` reports them, read from the pipeline's `queued_spans()` before the server stops and the pipeline shuts down, and `spans_queued_bytes_at_end` from `queued_bytes()`, an estimate. The queue counts a span from when the processor accepts it until its export resolves, so a batch being exported is still queued. The exported and lost counts are deltas over the window, while the queue fields are levels, so the sampled spans that ended during the window are approximately `spans_exported + sum(spans_lost) + spans_queued_at_end - spans_queued_at_start` (`queue_full` and `byte_budget` losses are rejected without being queued). The counters are read one after another, not atomically, so this is approximate. Spans still queued at the end are exported or lost after the window, and the result does not record which. How `otel-unreachable` loses spans depends on the platform: where a connection to a closed loopback port is refused at once (Linux, macOS), exports fail and spans are lost as `export_failed`; where the connection attempt hangs instead (Windows can), exports may time out and spans may be lost by another reason, such as a full queue.

## Regression gate

**Status (owner decision, 2026-11-04): diagnostic only.** The owner closed [#15](https://github.com/ferrum-edge/ferrum-alloy/issues/15) as not planned: regression budgets and a committed baseline need an isolated benchmark host, none is planned, and shared-VM data stays diagnostic. The gate therefore no longer runs on a schedule; it runs on manual dispatch and as the pull-request smoke below, and a failing gate is a prompt to look at the verdict, not a release blocker. The budgets, calibration and raw results below stay committed as evidence. Reopen #15 if an isolated GitHub-hosted environment becomes available or the policy changes. The 2026-10-31 policy is kept below as the method the gate implements.

**Policy (owner decision, 2026-10-31).** Benchmarks run on standard shared GitHub-hosted runners, and the regression gate holds Alloy to budgets derived from a measured noise model of those runners, not to a dedicated host. This replaces the requirement for an isolated environment ([infrastructure qualification](#infrastructure-qualification-2026-10-29)). It changes where evidence comes from, not how strict it is:

- Budgets are ratios to `plain` in the same cell, repetition, and invocation, never absolute rates or latencies. Runner-to-runner variation in absolute numbers mostly cancels in the ratio.
- The noise model is measured on unchanged code: independent runs of the full matrix, each on its own runner, from one source commit. Neither `plain`'s spread within one run nor a guessed tolerance is a noise floor.
- Budgets are kept per runner CPU model, and a run is only ever held to its own model's budgets. The standard runners come with at least six CPU models (Intel Xeon Platinum 8370C and 8573C, Intel Xeon 6975P-C, AMD EPYC 7763, 9V45, and 9V74, seen in this workflow's first runs), and the same code's ratios differ by more between CPU models (for `alloy` `small`/`h1`, about 7% in the throughput ratio and 13% in the p50 latency ratio between a Xeon 8370C and an 8573C runner (medians of five interleaved repetitions, 32 concurrent requests, 5-second windows), in hosted runs [41002220361](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41002220361) and [41000091456](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41000091456)) than between two stages of one run on one runner (under 1% in the throughput ratio), so pooling them would loosen every limit until it caught nothing.
- A CPU model's budgets are published only if they keep limits on at least half of its cell metrics and a synthetic regression on each of that model's own runners fails them. Otherwise no budget is committed for it.
- A metric too noisy to gate is left without a limit and listed, never given a wider one. That includes a limit that one of the model's own runs exceeds when held out.
- Budgets record the commit they were derived from. A change to the harness, a workload, the runner image, or the toolchain can move the ratios; recalibrate before relying on the gate across one.

The [`Benchmark regression gate`](../.github/workflows/bench-gate.yml) workflow implements this, on `main` only, with `examples/bench/hosted/gate.py`:

- **`calibrate`** (manual dispatch) runs eighteen unchanged-code calibration slots and one allocation-counting slot as parallel jobs, each on its own runner. GitHub assigns the CPU models, so eighteen slots give the common models enough runs; a model that gets too few is left uncalibrated. Every slot builds the release binary from the same commit, starts the [real Collector](#real-collector), runs the full 216-cell matrix with five interleaved repetitions (1,080 runs), and passes the same validation and Collector accounting as hosted qualification. Each calibration slot then runs its positive control on the same runner (below). The allocation-counting slot is archived evidence for allocation ratios; the derivation does not read it. A `derive` job runs even when some slots failed: it checks every complete slot artifact against its `SHA256SUMS` and the slot's recorded fields against its raw lines, derives and screens the budgets, checks the controls, lists the missing slots, and uploads the budget files with their derivation. A failed slot can be rerun alone, which reruns `derive`; the latest complete attempt of each slot is used. A second dispatch queues behind a running one instead of cancelling it.
- **`gate`** (manual dispatch on `main` only; it is no longer scheduled) starts five slots, so that at least one is likely to land on a calibrated model. Each reads its runner's CPU model before running a matrix: on a model without committed budgets it runs no matrix and says so; otherwise it runs one full matrix and checks it against that model's budgets. The gate fails when any slot exceeds a limit, when a slot job fails or ends without a verdict, or when no slot landed on a calibrated model. A verdict counts only the current run attempt's slots, so a partial rerun cannot combine attempts and fails; to retry a gate, rerun all its jobs or dispatch it again.
- **Pull requests** that change the workflow, `examples/bench/hosted/`, or `examples/bench/budgets/` run the same pipeline on a tiny matrix (`plain`, `alloy`, `otel-collector`; `small` and `cancel`; `h1`, `h2c`; three repetitions of 1 s, with a 50 µs control on `alloy` `small` `h1`) to exercise it, treating every runner as one model and with no coverage floor. The derivation must complete; whether it is accepted depends on which CPU models the few runners drew, so it is reported, not required. Their budgets are discarded; they are not evidence.

Every check runs `alloy-bench compare --budget` on the raw result lines, so the gate applies exactly the pairing rules below. Lines with errors never reach it: validation fails a slot with any client error.

### Deriving budgets

`gate.py derive` reads each calibration run's `compare` output and, for every cell other than `plain` and each of `throughput_ratio`, `latency_p50_ratio`, and `latency_p99_ratio`:

1. takes the run medians m₁ … mₖ (one per calibration run, each the median of five paired repetitions);
2. sets the **center** c to their median and the **spread** s to the largest |ln(mᵢ / c)|: the widest unchanged-code deviation observed;
3. sets the **margin** to 3 × s + 0.02 in log space, so a limit sits three spreads plus 2% beyond the center: `min_throughput_ratio` = c × e^−margin, rounded down to four decimals, and the latency maxima c × e^+margin, rounded up;
4. leaves the metric without a limit when the margin exceeds 0.20 (about 22%), or when it is unknown in any run.

Budgets are derived separately for each CPU model with at least five calibration runs, from that model's runs only; other models get none. Each model's budgets then pass three checks, in this order:

1. **Held-out screening.** Each of the model's runs is checked against limits derived by the same rule from the model's other runs (at least four). Every limit a held-out run exceeds is dropped from the model's budgets, and so is every limit that no fold derived (its spread crossed the cap whenever some run was left out), so it was never held out; each with its reason recorded. A metric that one unchanged-code run of its own model would fail is too noisy to gate.
2. **Coverage floor.** At least half of the model's cell metrics (192 cells × 3) must keep a limit after screening.
3. **Positive controls**, below.

The multiplier, floor, cap, minimum run count, coverage floor, and screening are fixed in `gate.py` and recorded in the budget index; they were set before the calibration they apply to.

A model's budgets are published only when **the synthetic regression is caught on its own hardware.** After its matrix, every calibration slot runs a positive control on the same runner with the same binary: `plain`, `alloy`, `alloy-logs`, and `alloy-diagnostics`, `small`, `h1` and `h2c`, five interleaved repetitions, with `--inject-service-ns 5000`, so every request to an Alloy stack busy-waits 5 µs on its serving thread before the router while `plain` is unchanged. Each of the model's controls must exceed at least one of the model's screened limits for those six cells. A model whose budgets would let the regression pass on one of its runners is not published, and neither is one whose control cells all lack limits.

The calibration is accepted when at least one model is published.

The derivation artifact holds the budget files, their index (`index.json`: source commit, calibration run, rule, and which file belongs to which CPU model), and `derivation.json`, which lists every candidate model's cells with their run medians, center, spread, margin, and limit or reason for having none, its held-out results and screened limits, its coverage, and each positive control's exceeded cells, plus the planned slots that are missing. Accepted budgets are committed under `examples/bench/budgets/` with that derivation, and the calibration's raw results under `examples/bench/results/`.

What this does and does not establish:

- A limit catches a change in a cell's ratio larger than its margin; smaller changes pass. The margin per cell is the gate's resolution there, and `derivation.json` records it.
- Held-out screening removes the limits that the calibration's own runs show to be fragile. It is a screen, not a measurement: the remaining limits passed it by construction, so it says nothing about how often an unchanged-code gate run fails, and each gate run checks up to 576 limits on one model at once. The gate's run history is the prospective record of that rate.
- A positive control shows the gate detects 5 µs per request in at least one of six `small` cells on that model, not that every cell resolves it. Each cell's margin in `derivation.json` is its resolution.
- Uncalibrated CPU models are not checked at all. If GitHub changes its runner hardware, the gate reports that no slot was calibrated and fails until a new calibration covers the new models.
- The service, client, and Collector share the runner's vCPUs. Ratios measure Alloy's cost relative to `plain` under that contention, not capacity.

A budget computed from result lines must use only lines with `errors == 0`, because a run with errors measured something other than the cell (fast failures inflate throughput), and must group lines by `run_id` before pairing a cell with `plain`, so that ratios never mix repetitions from different invocations, hosts, or commits. Only compare lines with the same `alloc_counting`.

### Calibration (2026-10-31)

[Run 41250532573](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41250532573) calibrated `main` at [`2d0b8a8`](https://github.com/ferrum-edge/ferrum-alloy/commit/2d0b8a843be7885e9222ab1598ad2b7f22ea24d7). Every slot succeeded on its first attempt: eighteen full matrices of 1,080 runs each with zero client errors and passing Collector accounting, eighteen positive controls, and the allocation-counting slot. The derivation was **accepted**, with one model published.

| CPU model | Calibration runs | Outcome |
|---|---:|---|
| AMD EPYC 7763 64-Core Processor | 9 | Published: `examples/bench/budgets/model-amd-epyc-7763-64-core-processor.json` |
| AMD EPYC 9V45 96-Core Processor | 4 | Uncalibrated (fewer than five runs) |
| AMD EPYC 9V74 80-Core Processor | 3 | Uncalibrated |
| Intel Xeon Platinum 8573C | 1 | Uncalibrated |
| Intel Xeon Platinum 8370C | 1 | Uncalibrated |

The gate checks only AMD EPYC 7763 runners. Half of the calibration slots landed on one, so all five gate slots miss one about one run in thirty, and that gate run fails for want of a calibrated run, as described above.

For AMD EPYC 7763:

- **Coverage:** at calibration, 540 of 576 cell metrics (93.8%) had a limit. 33 were too noisy (their nine-run spread put the margin above the cap; 28 of them are p99 latency, mostly in `stream` and `cancel` cells), and screening removed 3. One more limit was dropped by hand on 2026-11-15 (below), so the committed budgets now have 539 of 576 (93.6%), with 37 cell metrics ungated.
- **Held-out screening:** seven of the nine runs passed limits derived from the other eight. Two exceeded seven limits in all. Four of them, all p99 latency, were already without a limit in the full derivation, because adding the held-out run took their spread past the cap. Screening removed the other three, all `alloy-logs`: `min_throughput_ratio` and `max_latency_p50_ratio` in `stream` `h1-tls`, and `max_latency_p50_ratio` in `cancel` `h2c`.
- **Positive controls:** all nine were caught. Each exceeded three to five of the six control cells' screened limits.
- **Resolution:** the margin in log space has a median of 0.078 for `throughput_ratio` (0.034 to 0.193), 0.077 for `latency_p50_ratio`, and 0.114 for `latency_p99_ratio`. A margin of 0.078 means a cell's throughput ratio must fall by about 7.5% before its limit fails. Each cell's own margin is in `derivation.json`.

Centers (the median of the nine run medians) and limits for `small` over `h1`, for reference:

| Scenario | Throughput / `plain` | Limit | p50 latency / `plain` | Limit |
|---|---:|---:|---:|---:|
| `alloy` | 0.602 | ≥ 0.5755 | 1.688 | ≤ 1.7774 |
| `alloy-logs` | 0.517 | ≥ 0.4859 | 2.018 | ≤ 2.1687 |
| `alloy-logs-fmt` | 0.343 | ≥ 0.3228 | 3.000 | ≤ 3.1977 |
| `alloy-diagnostics` | 0.493 | ≥ 0.4340 | 2.073 | ≤ 2.2202 |
| `otel-unsampled` | 0.514 | ≥ 0.4840 | 2.020 | ≤ 2.1061 |
| `otel-sampled` | 0.480 | ≥ 0.4419 | 2.112 | ≤ 2.2279 |
| `otel-unreachable` | 0.463 | ≥ 0.4186 | 2.164 | ≤ 2.3129 |
| `otel-collector` | 0.396 | ≥ 0.3731 | 2.365 | ≤ 2.5622 |

These ratios are measured with the service, the client, and (for `otel-collector`) the Collector sharing four vCPUs, against a handler that does no work. They are a regression baseline, not a statement of Alloy's cost under production load.

**An earlier calibration, superseded.** [Run 41192218581](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41192218581) calibrated `bea5e73` with the same rule. It was also accepted, for AMD EPYC 7763 only (nine runs; limits on 552 of 576 cell metrics; all nine controls caught). Before its budgets were committed, [#269](https://github.com/ferrum-edge/ferrum-alloy/pull/269) changed `AlloyApp`'s middleware composition. That raised every Alloy scenario's ratios, so budgets from the older code would have let a regression of the same size pass. Between the two calibrations, the median change per scenario across its 24 cells was +1.4% to +2.2% in `throughput_ratio` and −1.3% to −2.1% in `latency_p50_ratio`; for `alloy` `small` `h1` the throughput ratio went from 0.572 to 0.602. In each scenario, two to five cells in each of `throughput_ratio` and `latency_p50_ratio`, and up to three in `latency_p99_ratio`, moved by more than the two calibrations' spreads combined, all toward lower cost; none moved that far toward higher cost. Only the newer calibration's budgets and raw results are committed. The older run's artifacts are retained by GitHub until 2027-01-29.

**After the calibration.** On 2026-11-14 `alloy-bench` stopped enabling `opentelemetry_sdk`'s `testing` feature, which nothing in the harness uses but which compiled the SDK's metrics and logs code into the binary ([#297](https://github.com/ferrum-edge/ferrum-alloy/issues/297)). The budgets were measured on the earlier binary. Because the gate is [diagnostic only](#regression-gate), it was not recalibrated for this change; the next calibration measures the current binary.

**One limit dropped by hand (owner decision, 2026-11-15).** `max_latency_p99_ratio` for `otel-sampled` `stream` `h1-mtls` is no longer in the committed budgets; that cell's throughput and p50 limits stay, so the gate still checks all 191 budgeted cells, now with 539 limits. On EPYC 7763 gate runs the metric is bimodal per repetition, near 1.2 or near 1.38, within one VM and one binary. All nine calibration runs were in the low mode (center 1.222), so the derived limit of 1.2983 sat between the modes, and a slot failed whenever three of its five repetitions landed in the high one. Gate runs [41829418237](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41829418237) (slot median 1.376) and [43685432885](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/43685432885) (1.372) failed on it alone, while their sibling EPYC 7763 slots passed it at 1.253 and 1.207. The limit is dropped rather than widened, as for any metric too noisy to gate. `derivation.json` records it with `gated: false`, the reason and those runs, and its coverage reads 539 of 576 (93.6%, down from 540 and 93.8% at calibration); the rest of the derivation is the calibration's output, unchanged. The next calibration replaces this edit.

The budgets, their index, and `derivation.json` are in `examples/bench/budgets/`. Every slot's raw result lines and control lines (gzipped; `slot.json` records the SHA-256 of the uncompressed file), Collector accounting, and environment are in `examples/bench/results/2026-10-31-hosted-calibration/`. `committed_budgets_parse_and_match_their_index` in `examples/bench/src/compare.rs` checks that every budget file the index names parses, that the index matches the derivation, and that each model's limits are exactly the derivation's gated metrics, with the same values, and its coverage counts them, so neither file can be edited alone.

### `alloy-bench compare`

`compare` applies those rules to result files:

```bash
target/release/alloy-bench compare results.jsonl [more.jsonl ...] [--budget budget.json]
```

- It reads every nonblank line of every file as an `alloy-bench/1` result and fails on any other line. Two lines for the same `run_id`, `commit`, `alloc_counting`, `rep`, scenario, workload, and transport also fail it, for example a file given twice.
- Lines with `errors > 0` are skipped, `plain` included; it reports how many on stderr.
- Lines are grouped by `run_id`, `commit`, `alloc_counting`, workload, and transport. Within a group, each line is paired with the `plain` line of the same `rep`. A line whose repetition has no error-free `plain` line with nonzero throughput is left unpaired and counted on stderr. A counting run is never paired with a non-counting one, and lines of different invocations are never paired, even with the same `rep`.
- For every scenario other than `plain` with at least one pair in each group, it prints one JSON line (`schema: "alloy-bench-compare/1"`) with the group, `pairs`, the paired `reps`, and the `n`, `median`, `min`, and `max` of `throughput_ratio` (`requests_per_second / plain's`), `latency_p50_ratio` and `latency_p99_ratio` (`latency_us.p50` or `p99 / plain's`, `null` when no pair has both latencies with plain's above zero), `plain_requests_per_second`, plain's observed spread in those repetitions, and `budget` (`null` unless a `--budget` file covers the cell). A scenario with no pair prints no line; the skipped and unpaired counts on stderr account for it. The median of an even count is the midpoint of the two middle values. A throughput ratio that is not finite (finite rates can still overflow it) fails the command.
- It fails when no line can be paired at all.

These are observations of one invocation, not a noise floor or a significance test.

`--budget FILE` checks each printed cell against a budget file. Budget files are derived by the [regression gate](#deriving-budgets), never written by hand. The file is JSON:

```json
{
  "schema": "alloy-bench-budget/1",
  "budgets": [
    {
      "scenario": "<scenario other than plain>",
      "workload": "<workload>",
      "transport": "<transport>",
      "alloc_counting": false,
      "min_throughput_ratio": "<number>",
      "max_latency_p50_ratio": "<number>",
      "max_latency_p99_ratio": "<number>"
    }
  ]
}
```

The placeholders stand for values a calibration supplies; the limits are JSON numbers. `scenario`, `workload`, and `transport` are required and must name a matrix value; `alloc_counting` defaults to `false`; at least one limit is required, and each limit is a positive number. Unknown keys, a second budget for the same cell, and a `plain` budget are rejected. A budget applies to every group with its cell and allocation mode, and each group is checked on its medians:

- `min_throughput_ratio` is exceeded when the median throughput ratio is below it;
- `max_latency_p50_ratio` and `max_latency_p99_ratio` are exceeded when the median latency ratio is above them, or unknown (unknown is not within a limit).

Each printed line then carries `budget: {"exceeded": [...]}` with the names of the exceeded limits (empty when within), or `budget: null` when no budget covers the cell. `compare` exits nonzero when any limit is exceeded or any budget matched no paired line (a budgeted cell that failed or was not run), after printing every line and listing the failures on stderr.

No number is quoted without its artifact, source commit, environment, and repetition count. The harness compiles in the workspace build. Its real-service unit health matrices use a 1-second warm-up and a fixed 5-second window for every workload and transport on both plain and Alloy servers. Cancellation health has a finite per-worker exchange budget below the pinned client's reset-retention capacity (see [Functional health tests](#functional-health-tests)). Other workloads retain continuous closed-loop load. The warmed cancellation regression uses a 100 ms warm-up with the same 5-second window. Separate boundary/probe and full-body regressions retain their 200 ms windows; the end-to-end tests (every scenario as a separate `alloy-bench run` process, and a one-cell `matrix` whose output is parsed) also retain 0.2-second windows. These are functional checks, not performance budgets or dedicated-host acceptance.

## Hosted qualification preparation

[Hosted benchmark qualification](../.github/workflows/newbenchmark-only.yml) runs the bounded preparation workload monthly on `main` and on pull requests that change that workflow file or `examples/bench/hosted/`, and the full matrix on manual dispatch (main only). Except for those pull requests it is not a pull request check, and nothing here establishes it as a required branch-protection gate. It checks out the exact immutable `github.sha` for the run and builds one optimized binary with debug symbols using the pinned toolchain and `Cargo.lock`. That binary supplies every profile and comparison in the artifact. Existing workspace CI still checks formatting, linting, and tests; qualification additionally runs the harness tests and the compiled `json_log` schema/snapshot tests without updating snapshots.

The fixed scheduled workload is bounded by a 60-minute job timeout and a 20-minute collection step:

- Callgrind profiles of `alloy-logs-fmt` and `alloy-logs`, each bounded to 90 seconds of wall time, with a 1-second measurement window, 0.2-second warm-up, eight concurrent HTTP/1.1 requests, and the `small` workload. Raw per-thread instruction/call graph dumps and function annotations are retained. These are one profile per formatter, including startup, preparation, warm-up, client work, and teardown. They locate candidate costs in unchanged code before any future optimization; they do not establish native elapsed-time costs or statistically repeated improvements. Callgrind changes scheduling and simulates instructions; see its [manual](https://valgrind.org/docs/manual/cl-manual.html).
- Five interleaved repetitions of `plain`, `alloy`, `alloy-logs`, and `alloy-logs-fmt`, with `small`, `h1`, 32 concurrent requests, the default 1-second warm-up and 5-second window: 20 runs. The matrix driver shuffles each repetition (see [Ordering](#running-it)); the 2026-10-04 sample below predates that and rotated by one cell per repetition, so its neighbors were correlated. Neither ordering eliminates drift or constitutes a measured noise floor.
- The same 20 runs in a separate allocation-counting pass. Only ratios within that pass are paired; its throughput is never compared with the ordinary pass.
- One smoke run of each OTEL scenario with the same load/window. Sampled exporters must make progress; unsampled must export/drop no spans; the unreachable exporter must report `export_failed`; the accepting stub must receive requests and bytes without export failures. Queue/byte-budget/shutdown losses remain raw facts, with no invented drop rate or performance threshold. These single runs check exercised behavior, not stability or real Collector health.
- Five interleaved repetitions of `plain`, `alloy`, and `otel-collector` exporting to a **real Collector** (`small`, `h1`, the same load/window): 15 runs. See [Real Collector](#real-collector).

The Linux probes capture service/client on-CPU time, process RSS (including the client and warm-up peak), and allocation counts only in the counting pass. Span counters cover the measurement window, excluding spans still queued at its end; their totals need not equal completed requests. The exporter queue at both edges of the window is recorded separately (`spans_queued_at_start`, `spans_queued_at_end`, `spans_queued_bytes_at_end`); the 2026-10-04 sample predates those fields. The stub returns an empty successful OTLP response without decoding spans. Its receipt checks establish only stub/exporter progress.

### Real Collector

The workflow starts the Collector already pinned for the end-to-end demo and in [`compatibility.json`](compatibility.json), `otel/opentelemetry-collector-contrib:0.161.0@sha256:fd328de2552466ad78385e1b1289c3f2402b1c45f265b252aab1955b42845ac1` (a pairing test keeps the pins equal), as a container on the same runner. Its configuration is [`examples/bench/hosted/collector.yaml`](../examples/bench/hosted/collector.yaml): an OTLP/HTTP receiver, no processor, and a `nop` exporter, so the receiver's own counters are the delivery evidence. Its ports listen on loopback only, it has a 1 GiB memory limit and no CPU limit, and it is never restarted. The configuration's hash is in `inputs.sha256`, and the image ID and digests are in `environment.txt`. Nothing is provisioned or paid for, and no credentials are involved.

Around the `collector` stage, and around the full matrix on dispatch, `qualify.py` reads the Collector's health endpoint, its Prometheus metrics, and `docker container inspect`, and keeps the raw metrics. It fails the stage unless:

- the Collector is healthy, running, never OOM-killed or restarted, and the same container before and after;
- the otlp receiver's `accepted` and `refused` span counters exist after the matrix, and no receiver counter goes backwards or disappears;
- `accepted` grew by at least the sum of `spans_exported` over the `otel-collector` windows, since every span the exporter counts as exported got a success response. This is a lower bound, not span-by-span reconciliation: the growth also includes spans outside the windows, so a shortfall smaller than that slack would pass this check. Per-row `export_failed` and the refused and failed counters cover the failure paths;
- `refused` and, when the Collector reports it, `failed` did not grow;
- `otel-collector` result lines report `collector_requests` and `collector_bytes` as `null`. Those fields describe only the stub, so a real Collector's receipt is never substituted with them.

`<name>-collector.json` records the receiver deltas, the window exports, and the spans accepted outside the windows (warm-up, retries, and the drain at shutdown, together; the harness does not separate them). It also records the Collector container's CPU time during the matrix and its cgroup peak memory before and after (`memory.peak` is a high-water mark since the container started, so the full matrix's value includes the earlier stage), each when the runner exposes it and `null` otherwise. Metrics are requested in the classic Prometheus text format. The Collector's log and final `inspect` are retained even when the job fails.

This qualifies a real, healthy Collector as the export target. It does not qualify the environment: the Collector competes for the same shared vCPUs as the service and client, so its cost is part of what `otel-collector` measures here. Its configuration has no batching, queueing, or onward export, unlike a production pipeline.

`examples/bench/hosted/qualify.py` validates all expected cells and repetitions, source/run identifiers, release environment, allocation mode, offered load, nonzero requests, zero client errors, supported CPU/RSS counters, and, for OTEL scenarios, the window-edge queue counters (zero for `otel-unsampled`). Missing or zero CPU probes, missing RSS, missing/empty profiles, profiler incompatibility, timeout, nonzero subprocess exits, and validation failures fail qualification. There is no `continue-on-error` and no waived gate. Commands run in process groups; timeout/cancellation terminates the group, including matrix children, and joins the directly owned child. Cleanup errors also fail. Runner termination can prevent final artifact upload; a missing artifact or `running` stage is incomplete evidence.

The supported profile layout is Callgrind format version 1 with the fixed options above: one final `part: 1` dump per thread, `positions: instr line`, and exactly `events: Ir`. Valgrind appends a thread ID to [separate-thread filenames](https://valgrind.org/docs/manual/cl-manual.html#cl-manual.options); the captured Valgrind 3.22 output uses `profile-<scenario>.callgrind.<PID>-<thread>` with at least two thread digits (`-01`, `-02`, ..., `-10`). The validator binds that canonical name to the owned profiler process PID and the dump's `pid`, `thread`, exact benchmark command, and creator version matching stderr. It requires the format marker, cache descriptions, a basic-block range starting at zero, and `Program termination` trigger. Partial/combined dumps, other metadata layouts, unknown suffixes/PIDs, symlinks, and extra profile files fail closed.

Valgrind 3.22 also creates a zero-byte unsuffixed `profile-<scenario>.callgrind.<PID>` placeholder. Only this matching base may be ignored, and only after all numbered thread files qualify, including the main thread (`-01`). Every child must be nonempty and complete, with one positive integer summary, a final matching positive `totals` footer, and a valid instruction/call/jump body whose self costs equal that total. Inclusive call costs are excluded from the sum; see the [Callgrind format](https://valgrind.org/docs/manual/cl-format.html). The sum across all children must match the same PID's positive final `Collected` count with exact `Ir` events in stderr, so a missing child cannot pass on the strength of another thread. A nonempty base or any empty/malformed child fails. Every qualified child must then complete its bounded annotation with no stderr diagnostics and matching instruction totals. Raw placeholders and rejected files remain in the artifact. These completeness checks do not establish native CPU costs or a performance gain; the completed preparation run is recorded below.

The run artifact `alloy-benchmark-<head SHA>-<run ID>-<attempt>` contains raw JSONL, stdout/stderr, exact commands and limits, stage status, source and lock/toolchain hashes, binary hash, runner image/OS/kernel/CPU/load/tool versions, raw profiles, summaries, and a `SHA256SUMS` manifest. Artifacts expire after 30 days; preserve them before citing results. Summaries pair throughput with `plain` and typed logs with fmt logs in the same repetition, invocation, workload, transport, commit, and allocation mode. They report median/range and `plain`'s observed spread, explicitly **not a noise floor**, budget, significance test, historical before/after comparison, or claimed improvement. Interpret them together with every raw row's environment.

On `main`, the workflow's input-free `workflow_dispatch` can collect the full 216-cell matrix with five repetitions (1,080 runs), plus the preparation passes above. Both the workflow and driver reject full execution from other refs. The full job is bounded to 210 minutes; full collection to 180 minutes, and the full matrix subprocess to 150 minutes. Dispatch is an owner/root action; this implementation does not launch it. Its `otel-collector` cells export to the [real Collector](#real-collector), with the same accounting. It still uses a standard shared GitHub-hosted runner, so its artifact is **experimental**, even when complete. It cannot satisfy #15's dedicated baseline, committed raw data, derived budgets, or regression enforcement, or #16's demonstrated improvement beyond measured noise. The bounded preparation evidence below does not change those acceptance limits.

The workflow has only `contents: read`, SHA-pinned actions, a digest-pinned Collector image, no persisted checkout credentials, caches, secrets, `pull_request_target`, or reusable untrusted workflow calls. It neither provisions infrastructure nor changes account settings. A dedicated acceptance workflow must be a separately reviewed main-only change.

## Infrastructure qualification (2026-10-29)

Before collecting a baseline, the existing, already approved resources were checked against [external unblock checklist](#external-unblock-checklist) item 1. Nothing new was provisioned or paid for.

| Resource | Status on 2026-10-29 | Qualifies for item 1? |
|---|---|---|
| Standard GitHub-hosted `ubuntu-26.04` (all current workflows) | Available, no cost for this public repository | No. A shared VM with no provider evidence of exclusive CPUs or frequency control. |
| GitHub-hosted larger runners | None provisioned for the organization (the organization's hosted-runners API lists none) | No. Provisioning one is new spending, and a larger VM label alone is insufficient (item 1). |
| Third-party runner groups configured at the organization level | Runner groups exist; no repository workflow uses them and no runner is registered | No. They are not GitHub-hosted, which the policy requires. Using them would be a policy change. |
| Pinned Collector image (demo and compatibility pin) | Available | Yes, for item 2's Collector, co-located on the shared runner: see [Real Collector](#real-collector). |

**Decision (2026-10-29): dedicated-baseline acceptance is deferred, and the policy is unchanged.** No existing resource provides an isolated GitHub-hosted environment with verified CPU and frequency controls.

**Superseded (2026-10-31).** The owner chose the second option this section left open: shared GitHub-hosted runners with a measured unchanged-code noise model instead of isolation. The [regression gate](#regression-gate) states the policy and its acceptance checks. No runner was provisioned or paid for, and third-party runners remain unused.

## Hosted evidence (2026-10-04)

[PR #140](https://github.com/ferrum-edge/ferrum-alloy/pull/140) merged at `d7ddb3688e058ec3cc2e17d166a801aa0037b5b1`. Its reviewed producer head was [`d1baa65e03f5000d7da1acfc3b2712f72ae72510`](https://github.com/ferrum-edge/ferrum-alloy/tree/d1baa65e03f5000d7da1acfc3b2712f72ae72510): all 19 checks across two workflows passed, including [producer run 37216954327](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/37216954327). The separate [main push CI 37218434984](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/37218434984) passed on the merge commit. These are completed source checks, not a claim about later commits.

Artifact [`11308638664`](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/37216954327/artifacts/11308638664), named `alloy-benchmark-d1baa65e03f5000d7da1acfc3b2712f72ae72510-37216954327-1`, retains the actual source, input/lock/toolchain and binary hashes, environment, commands, raw output and `SHA256SUMS`. Its integrity manifest was checked during the static ledger refresh. The environment is a **shared Ubuntu 24.04 GitHub VM**, x86_64, four visible CPUs, Intel Xeon Platinum 8573C; this is not evidence of pinned frequency or dedicated physical CPUs. The artifact contains:

- One Callgrind profile per existing formatter (`alloy-logs`, `alloy-logs-fmt`), each with ten final per-thread dumps, matching summary/footer and profiler totals, plus annotations. Callgrind reports simulated instructions, including preparation/client/teardown work, not a native production CPU baseline.
- 20 ordinary comparison records and 20 separate allocation-counting records: four scenarios (`plain`, `alloy`, `alloy-logs`, `alloy-logs-fmt`), five interleaved repetitions each, `small` / `h1`. On-CPU/RSS observations and allocation counters retain their environment and mode; counting and ordinary timings must not be mixed.
- Four OTEL smoke records. `otel-collector` used the in-process accepting stub, not a real Collector.

This is **experimental preparation**. It establishes neither a qualified noise floor nor the full 216-cell/1,080-observation acceptance matrix, real Collector health, historical before/after production gains or regression budgets. Production logging was unchanged by #140. Issues [#15](https://github.com/ferrum-edge/ferrum-alloy/issues/15#issuecomment-5982335298) and [#16](https://github.com/ferrum-edge/ferrum-alloy/issues/16#issuecomment-5982335463) then remained open, blocked on dedicated acceptance, until the [2026-10-31 policy](#regression-gate). Artifacts expire after 30 days; root must preserve the evidence before it expires. The [external unblock checklist](#external-unblock-checklist) names the owner-dependent steps.

## Functional health tests

The harness's unit tests check that every cell works; they are not performance evidence.

- **Real-service matrices.** `plain_serves_every_workload_over_every_transport` and `alloy_serves_every_workload_over_every_transport` run every workload over all six transports against the real servers, with four workers, two streams per H2 connection, a 1-second warm-up and a fixed 5-second window. Each cell must complete work with nonzero latencies and zero errors, with exact body accounting and report labels. A 200 ms window was too short for a shared debug-build runner to complete work reliably.
- **Bounded cancellation.** Unlimited first-frame cancellations exceed pinned h2 0.4.19's 50 retained local resets per connection (`src/proto/mod.rs`); DATA that then arrives for a forgotten stream consumes the separate library-reset limit and ends the connection with `ENHANCE_YOUR_CALM` / `too_many_internal_resets`. Cancellation cells therefore give each worker a budget of eight exchanges in warm-up and eight in measurement, so two workers per connection need at most `2 × (1 + 8 + 8) = 34` retained resets, including preparation. Exactly 32 measured cancellations and no H2 reconnects are required. A budgeted run's client driver fails after 5 seconds per budgeted exchange (85 seconds for this budget: one preparation exchange plus two phases of eight) instead of hanging the test binary. `late_data_requires_retained_reset_state_for_http2_reuse` pins the reset-retention behavior on the wire. Continuous CLI load has no budget. The benchmark client therefore disables h2's local error-reset limit (`max_local_error_reset_streams(None)` in `client::handshake`): sustained cancellation makes the server's DATA, already in flight when each stream was cancelled, arrive after the 50 retained resets have moved on, and each such frame costs one of the 1,024 resets h2 allows by default before ending the connection. That limit guards a client against a hostile server; the server under test is not one, and its frames are what is measured. Before this, the first full matrix on `main` ([run 41180529588](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41180529588), AMD EPYC 7763, five repetitions) failed validation with client errors in 46 of its 1,080 runs, every one of them `cancel` over `h2c`, `h2-tls`, or `h2-mtls`, `plain` included. `sustained_late_frames_never_trip_the_clients_reset_limit` makes the production handshake send more than 1,024 such resets and keep its connection (its late frames are on streams that ended and were released, which draws the same reset without depending on h2's one-second reset retention, so on how fast the test runs), and the PR smoke matrix runs `cancel` over `h2c`.
- **Warmed cancellation.** `cancellation_remains_healthy_after_normal_warmup` uses the same budget with a 100 ms warm-up (#143), which can end with workers mid-exchange, and the matrices' 5-second window. It requires exactly 32 measured cancellations. Its former 200 ms window measured none when a slow shared runner spent it on h2-mtls cancellations. The causal `http1_cancellation_reconnects_and_http2_does_not` fixture gates first DATA frames instead of relying on the window, and checks HTTP/1 reconnects and HTTP/2 reuse on all six transports.
- **Partial frames.** Hyper's HTTP/1 decoder can return part of a declared chunk, so a cancellation reads between one byte and 1 KiB.

The two matrices and the warmed cancellation test take about 145 seconds, almost all of it their fixed windows. Each `Test` job runs them once, in its all-features step; the default-features step skips them with `--skip`. The bench declares no features of its own, `plain` runs no Alloy code, and the default `alloy` stack enables none of the features (`jwt`, `http-client`, `compression`, `cors`) that the default-features step leaves out of `ferrum-alloy`, so a second run would test the same code. The step still builds the bench and runs its other tests.

The budgeted workers previously sent one more request on each retained H2 sender after the measurement deadline. The 15-second timeout in [#142](https://github.com/ferrum-edge/ferrum-alloy/issues/142) first occurred on the commit that added that test-only probe, and its one instrumented recurrence stalled waiting for the probe's response headers. The probe was removed, together with the test-only observers built to investigate it.

## External unblock checklist

**Status (2026-11-04).** [#15](https://github.com/ferrum-edge/ferrum-alloy/issues/15) is closed as not planned: item 1 has no isolated environment, and shared-runner results are [diagnostic only](#regression-gate). Items 2 and 3 are met: the regression gate runs on `main` only. Item 4's [calibration](#calibration-2026-10-31) is committed with its raw results as evidence, not as an accepted baseline. Item 5 is met, as mapped there, by [logging cost on hosted runners](#logging-cost-on-hosted-runners-2026-10-31). The items below are kept as written for the record.

The owner/root must provide these concrete inputs and evidence before dedicated baseline acceptance or a budget can be proposed. All execution remains in GitHub-hosted CI; no local or self-hosted repository execution is an alternative:

1. **Hosted execution environment:** an already provisioned GitHub-hosted Linux runner label/group, image/version, x86_64 CPU model/count and memory, execution allowance for the full matrix, and provider evidence of exclusive/isolated CPU allocation and frequency controls. Record affinity, governor, frequency/turbo policy, competing load, and how controls are verified throughout each run. Standard `ubuntu-24.04`, a larger VM label, or a `performance` governor alone is insufficient. If GitHub cannot supply these controls, record the acceptance criterion as blocked; do not label shared-VM observations dedicated or invent an isolation guarantee. This change does not provision paid runners or modify runner/account settings.
2. **Real Collector:** done on the shared runner, see [Real Collector](#real-collector). The workflow runs the release-tagged, digest-pinned demo Collector beside the benchmark with a committed configuration and memory limit, and fails unless the receiver's before/after accepted counts cover every window export with nothing refused or failed, the Collector stays healthy and is never restarted, and its logs are retained. On a dedicated environment, the same container moves with the job. A Collector on separate hardware would need its own owner-approved endpoint, without credentials in PRs or artifacts. Per-request export responses, including partial-success details, are not recorded; refused and failed receiver counters stand in for them. The benchmark's external-Collector request/byte fields stay `null`; stub counters are never substituted for real evidence.
3. **Main-only workflow review:** pin the runner in a new reviewed change with fixed source selection, no arbitrary ref/endpoint dispatch input, finite timeouts, complete cleanup, raw artifact hashes, and minimum permissions. Keep untrusted PR execution on the standard ephemeral runner. The full matrix already passes `--collector-endpoint` to the pinned real Collector.
4. **Baseline and noise evidence:** archive and commit the complete raw results under `examples/bench/results/` with immutable source and binary/lock hashes, environment/control evidence, all 216 cells, at least five interleaved repetitions, zero client errors, and Collector health/drop facts. Collect repeated unchanged-code controls to derive the noise model; the five observed `plain` values on a shared runner are insufficient. Record allocation passes separately. Derive per-cell ratios and proposed budgets from that evidence, then review a failing regression gate against that baseline; do not choose arbitrary hard limits.
5. **Logging follow-up:** inspect both hosted profiles, identify a supported cost hypothesis, preserve the existing compiled JSON schema snapshot, and only then propose a production change. A same-binary typed/fmt comparison evaluates the existing implementation; any future before/after claim requires immutable before and after sources, a dedicated environment, paired interleaved repetitions, and measured unchanged-code noise. Keep [#16](https://github.com/ferrum-edge/ferrum-alloy/issues/16) open until that evidence supports an improvement.

## Results (2026-09-26, previous harness)

These results predate this matrix. They were measured with the previous version of the harness, in which `plain` was `axum::serve` without `TCP_NODELAY`, the client was hyper-util's pooled client, and each result line named its scenario in Rust case (`Plain`, `AlloyLogs`) inside an object that the external runner wrapped with `rep` and `load1`. The command was:

```bash
target/release/alloy-bench --scenario <scenario> --payload small --connections 32 --seconds 5 --warmup 1
```

- **Environment:**
  - Apple M4 (10 cores), 16 GiB, macOS 26.6.1;
  - Rust 1.98.1, release profile;
  - source is commit `232a9a7` plus the working-tree changes committed with this document.
- **Background load:** the machine was shared with other work. The 1-minute load average was 9 to 15 during the runs, and it is recorded with every result.
- **Ordering:** the six scenarios were interleaved within each of 5 repetitions, so background load affects them similarly.

HTTP/1.1, small payload, 32 connections. Each value is the median of 5 runs, and no run had errors.

| Scenario | Requests/s | Range | Relative to `plain` | p50 | p99 |
|---|---:|---:|---:|---:|---:|
| `plain` | 177,114 | 175,565 – 178,403 | 1.00 | 176 µs | 336 µs |
| `alloy` | 132,845 | 130,135 – 133,736 | 0.75 (0.73 – 0.76) | 235 µs | 461 µs |
| `alloy-logs` | 60,563 | 58,588 – 61,690 | 0.34 (0.33 – 0.35) | 520 µs | 1,034 µs |
| `otel-sampled` | 112,029 | 110,707 – 113,943 | 0.63 (0.62 – 0.65) | 279 µs | 528 µs |
| `otel-unsampled` | 126,031 | 121,323 – 127,364 | 0.71 (0.69 – 0.72) | 250 µs | 480 µs |
| `otel-unreachable` | 113,013 | 110,049 – 114,030 | 0.64 (0.62 – 0.65) | 280 µs | 521 µs |

The "Relative to `plain`" range pairs each run with the `plain` run of the same repetition.

The raw results, one JSON line per run, are in `examples/bench/results/2026-09-26-macos-m4-interleaved.jsonl`.

## Reading the results

- On a handler that does no work, Alloy's default stack adds about 60 µs at p50 and costs about a quarter of peak throughput. A handler doing real I/O would dilute this, but this run did not measure one.
- **JSON access logging was the dominant cost**, more than the rest of the stack combined, even though its output goes to a sink. tracing-subscriber's JSON formatter re-parses and re-serializes all of a span's fields on every `Span::record` call, and the request span was recorded field by field. The batching change below addresses this.
- An **unreachable collector costs the same as a healthy (discarding) exporter**. Export failures stay off the request path. The previous harness did not record how many spans the bounded queue dropped; the current one reports it as `otel.spans_lost`.
- Unsampled OpenTelemetry still costs about 5% relative to `alloy`, for the bridge and the sampling decision.

## Record batching

The request span's fields are now recorded in one `record_all!` call per phase (request start, response headers, finalization) instead of one `record` call per field. Before the change a request made about 10 such calls with default settings; after it, 3 (plus none for disabled optional fields).

The results table above predates this change, and its `alloy-logs` row used tracing-subscriber's default JSON layout. The comparison below instead uses the layout of Alloy's own `init::fmt_layer`: flattened events, current span, no span list.

**Method:**

- The binary was built before and after the change from the same tree.
- Runs alternated before and after within each scenario, for 5 repetitions, with 32 connections, 5 s per run, HTTP/1.1, and the small payload.
- The 1-minute load average was **11 to 22** during these runs, higher than for the table above. Absolute numbers are therefore lower, and only the paired ratios are meaningful.

| Scenario | Before (median req/s) | After (median req/s) | After / before, median (range) | p50 before → after |
|---|---:|---:|---:|---:|
| `plain` (unchanged code: noise floor) | 129,996 | 125,127 | 0.95 (0.91 – 1.08) | 223 → 226 µs |
| `alloy` | 86,274 | 93,324 | 1.07 (0.85 – 1.32) | 334 → 311 µs |
| `alloy-logs` | 47,999 | 57,148 | **1.43 (1.15 – 1.55)** | 643 → 502 µs |
| `otel-sampled` | 61,720 | 68,467 | 1.10 (0.92 – 1.13) | 440 → 400 µs |

- **JSON logging:** throughput improved by more than the noise floor in every paired run.
- **Other scenarios:** the changes are within the noise measured on unchanged code, so the only supported claim is that they did not regress.
- **Raw data:** `examples/bench/results/2026-09-26-macos-m4-record-batching-ab.jsonl`.

## Alloy JSON layer

`init::fmt_layer` now formats `json` logs with Alloy's own layer, `ferrum_alloy_telemetry::json::JsonLayer`, instead of tracing-subscriber's JSON `fmt` layer. The line layout is unchanged; see [configuration](configuration.md#logging).

**Why it should be cheaper:** tracing-subscriber keeps a span's fields as one JSON string. Each `record` call parses that string into a map, adds the new values, and serializes the whole map again. Each event parses the current span's string once more to embed it. Alloy's layer keeps every span field as its rendered JSON value in a span extension, so recording renders only the new values and an event copies stored bytes. Each event is rendered once, into a reused per-thread buffer, and written with one `write_all`. For the request span this removes three parse-and-reserialize passes per request (one per `record_all!` phase) and one parse for every event logged inside it, including the access event.

**Expected effect:** a smaller gap between `alloy-logs` and `alloy`. The original layer change had no accompanying profile or benchmark. [Logging cost on hosted runners](#logging-cost-on-hosted-runners-2026-10-31) measures it.

**How to measure it:** both formatters are in the same binary, so one build is enough. `alloy-logs-fmt` logs through the tracing-subscriber JSON formatter the layer replaced, and every matrix interleaves it with `alloy-logs` within each repetition. `lines_match_the_tracing_subscriber_json_formatter` in `crates/ferrum-alloy-telemetry/tests/json_log.rs` checks that both write the same bytes, so the comparison is of two implementations of one output.

## Logging cost on hosted runners (2026-10-31)

This is the evidence for [#16](https://github.com/ferrum-edge/ferrum-alloy/issues/16). The [2026-10-31 policy](#regression-gate) measures logging cost the same way as the regression gate, on shared hosted runners with the noise measured on unchanged code. Under it, #16's recorded criteria are met as follows, including what is not provided:

- **Pre-change baseline:** the formatter the layer replaced in [#47](https://github.com/ferrum-edge/ferrum-alloy/pull/47), still in the same binary as `alloy-logs-fmt` and interleaved with `alloy-logs` in every repetition. No build from before #47 was measured.
- **Profiles:** hosted Callgrind profiles of both formatters, below. Callgrind counts simulated instructions; no native (sampled CPU time) call-stack profile was taken.
- **Schema and byte compatibility:** `lines_match_the_tracing_subscriber_json_formatter` (see [Alloy JSON layer](#alloy-json-layer)) and the access-line snapshot in `json_log.rs`.
- **Gain beyond measured noise:** the throughput table below.

**Profiles.** Callgrind profiles of both formatters (`small`, `h1`, eight concurrent requests, 1-second window) from hosted qualification [run 41180529588](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41180529588) on `main` at `cd5edac` (AMD EPYC 7763). That predates [#269](https://github.com/ferrum-edge/ferrum-alloy/pull/269), which changed the middleware stack but neither formatter, so the formatters' own costs are those at the calibration commit; the shares outside them would differ there. Share of each profile's instructions, across its ten threads:

| Where | tracing-subscriber JSON (`alloy-logs-fmt`) | Alloy JSON layer (`alloy-logs`) |
|---|---:|---:|
| serde_json parsing (`read.rs`, `de.rs`) | 6.4% | 0.0% |
| serde_json serialization (`ser.rs`) | 8.0% | 0.0% |
| tracing-subscriber `fmt` | 16.2% | 0.2% |
| UTF-8 validation (`core::str::converts::from_utf8`) | 10.9% | 0.4% |
| `ferrum_alloy_telemetry::json` | 0.0% | 21.6% |
| malloc/free | 7.7% | 9.0% |
| memcpy/memmove/memcmp/memset | 10.1% | 10.8% |

Rows are self-instruction buckets matched by source path or symbol. About 41% of the formatter's instructions fall in the serde_json, tracing-subscriber `fmt`, and UTF-8 validation buckets; this is mostly the re-parsing and re-serializing of span fields described [above](#alloy-json-layer), plus tracing-subscriber's general output formatting. The layer spends about 0.6% in those buckets. Its own rendering, 21.6%, is now the largest logging cost. Shares, not totals, are comparable: each profile serves as many requests as its window allows. Hosted run [41002220361](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/41002220361) on an Intel Xeon Platinum 8370C gave the same shares within 0.1 point. Callgrind counts simulated instructions, including the client and teardown, not native time. The annotations, the run's `SHA256SUMS`, environment, and commands are in `examples/bench/results/2026-10-31-hosted-profiles/`, with `buckets.py`, which computes this table from them.

**Throughput.** In each of the nine AMD EPYC 7763 runs of the [calibration](#calibration-2026-10-31), the median over five repetitions of `alloy-logs` throughput divided by `alloy-logs-fmt` throughput, per cell. The noise floor is e^margin of that model's `alloy-logs` `throughput_ratio` in the same cell, the [derived](#deriving-budgets) bound on unchanged-code variation; a cell counts as beyond noise when even its lowest run median exceeds it. This rule was fixed before the calibration's results were read.

| Workload | Transport | Typed / fmt, median of runs (lowest – highest) | Noise floor | Beyond noise |
|---|---|---:|---:|---|
| `small` | `h1` | 1.516 (1.496 – 1.520) | 1.064 | yes |
| `small` | `h1-tls` | 1.420 (1.396 – 1.434) | 1.101 | yes |
| `small` | `h1-mtls` | 1.419 (1.409 – 1.443) | 1.101 | yes |
| `small` | `h2c` | 1.508 (1.495 – 1.514) | 1.067 | yes |
| `small` | `h2-tls` | 1.460 (1.436 – 1.476) | 1.058 | yes |
| `small` | `h2-mtls` | 1.467 (1.451 – 1.471) | 1.042 | yes |
| `large` | `h1` | 1.278 (1.242 – 1.322) | 1.082 | yes |
| `large` | `h1-tls` | 1.193 (1.174 – 1.208) | 1.091 | yes |
| `large` | `h1-mtls` | 1.198 (1.186 – 1.210) | 1.128 | yes |
| `large` | `h2c` | 1.189 (1.132 – 1.205) | 1.101 | yes |
| `large` | `h2-tls` | 1.164 (1.156 – 1.170) | 1.075 | yes |
| `large` | `h2-mtls` | 1.163 (1.152 – 1.172) | 1.079 | yes |
| `stream` | `h1` | 1.148 (1.139 – 1.159) | 1.053 | yes |
| `stream` | `h1-tls` | 1.131 (1.071 – 1.134) | 1.212 | no |
| `stream` | `h1-mtls` | 1.128 (1.122 – 1.153) | 1.041 | yes |
| `stream` | `h2c` | 1.042 (1.034 – 1.052) | 1.046 | no |
| `stream` | `h2-tls` | 1.039 (1.033 – 1.046) | 1.038 | no |
| `stream` | `h2-mtls` | 1.037 (1.017 – 1.053) | 1.067 | no |
| `cancel` | `h1` | 1.047 (1.032 – 1.063) | 1.089 | no |
| `cancel` | `h1-tls` | 1.020 (1.012 – 1.029) | 1.074 | no |
| `cancel` | `h1-mtls` | 1.017 (1.009 – 1.026) | 1.088 | no |
| `cancel` | `h2c` | 1.057 (1.031 – 1.080) | 1.226 | no |
| `cancel` | `h2-tls` | 1.052 (1.040 – 1.058) | 1.063 | no |
| `cancel` | `h2-mtls` | 1.057 (1.042 – 1.127) | 1.065 | no |

- **Supported:** Alloy's layer raises throughput beyond measured noise in 14 of 24 cells: every `small` and `large` cell (by 16% to 52% at the median), and `stream` over `h1` and `h1-mtls`.
- **Not shown:** a gain in `cancel` cells, in `stream` over HTTP/2, or in `stream` over `h1-tls`. In each of them at least one run's median is within the noise floor (the medians of runs are 1.02 to 1.06, and 1.13 for `h1-tls`, whose floor is 1.21), so the only supported claim there is that the layer is not measurably slower.
- The [superseded calibration](#calibration-2026-10-31), with the same rule, gave the same verdict in every cell except `stream` over `h1-tls`, which it found beyond noise (15 of 24).
- This is one CPU model with co-located client and service; it is not a statement about production throughput.

No further logging change is proposed from this evidence. The profile shows no re-parse cost left to remove; a future optimization would target the layer's own rendering and needs its own before/after measurement through the [regression gate](#regression-gate).

## Layer composition (2026-10-31)

`AlloyApp` used to apply each of its layers with its own `Router::layer` call. Every call wraps every route in a new boxed, cloneable service, and axum clones a route's box, with every box under it, each time the route is called, so each extra layer cost several allocations per request, at every level of the stack. An allocation profile of the `alloy` scenario (sampled backtraces from the counting allocator) attributed about half of the service's allocations to cloning those routes and boxing their futures. The layers are now composed into one stack and applied with one `Router::layer` call per router (the application routes, and liveness without admission). The order is unchanged: telemetry, the Edge policy, CORS, compression, the panic boundary, the body limits, admission (not on liveness), the headers deadline, and normalization, outermost first.

**Allocations** (`--alloc-counting`, one run per cell and build, 2-second window, both builds from the same tree with the pinned toolchain): every Alloy scenario, workload, and transport measured makes 40 fewer allocations per request, and `plain` is unchanged.

| Cell | `plain` | `alloy` before → after | `alloy-logs` before → after | `otel-sampled` before → after |
|---|---:|---:|---:|---:|
| `small` / `h1` | 15 | 88 → 48 | 98 → 58 | 120 → 80 |
| `small` / `h2c` | 14 | 89 → 49 | 99 → 59 | 122 → 82 |
| `small` / `h1-tls` | 18 | 91 → 51 | 101 → 61 | 123 → 83 |
| `large` / `h1` | 16 | 90 → 50 | 100 → 60 | 122 → 82 |
| `stream` / `h1` | 14 | 89 → 49 | 99 → 59 | 121 → 81 |

The other measured cells (`large` and `stream` over `h2c` and `h1-tls`) show the same 40-allocation drop. Allocation counts do not depend on machine load. Bytes per request fall by about 3 KB in most cells; over `h2c` with `stream`, bytes vary by tens of KB between repeated runs of one build, so that cell's bytes are not comparable. `alloy_defaults_add_a_bounded_number_of_allocations_per_request` in `examples/bench/src/alloc.rs` serves `small` in process and fails if the defaults add too many allocations per request over the bare router: at first more than 45, now more than 24 (see [request allocations](#request-allocations-2026-12-22)). When it was added they added 30 with the benchmark's `ferrum-alloy` features (`otel`, `tls`, `diagnostics`, none of which adds a layer by default) and 34 under `cargo test --workspace --all-features` (the `edge` layer), against 70 with the benchmark's features before the change.

**Service time in process:** a single-threaded loop served `small` through the composed router 100 requests at a time, 400 batches per measurement, and kept the fastest batch. The figures came from a scratch version of the loop; the same loop and batch sizes are committed as `cargo test --release -p example-bench in_process_service_time -- --ignored --nocapture`, to be run in each build. The fastest batch is the one least disturbed by other load. Builds alternated four times, with three measurements each. `alloy` took 4.97 to 5.01 µs per request before and 3.95 to 4.00 µs after (−20%), and the bare router took 0.53 to 0.58 µs throughout. That excludes the connection, hyper, and the client.

**Throughput:** 5 interleaved repetitions of `plain`, `alloy`, and `alloy-logs` with `small` over `h1` and `h2c`, at a 1-minute load average of 14 to 32 on 10 cores. Unchanged `plain` code moved by 0.90 (0.83 – 0.95) on `h1` and 1.05 (0.55 – 1.34) on `h2c` between builds, so these runs cannot show a throughput change. Medians, after/before: `alloy` 1.14 on `h1` and 1.30 on `h2c`; `alloy-logs` 1.01 and 1.03. These are noise-level observations, not a claimed improvement; the [regression gate](#regression-gate) on hosted runners is where a throughput change can be resolved.

**Raw data:** `examples/bench/results/2026-10-31-macos-m4-layer-composition-alloc.jsonl`, `…-ab.jsonl`, and `…-in-process.txt`.

## Request allocations (2026-12-22)

Four of Alloy's own layers (the body limit, admission, the headers deadline, and normalization) boxed their future on every request, also when their limit was disabled; every request body was boxed twice, also when it was empty; and the telemetry layer copied the request id for each use and built the route label and the span name as new strings. `AlloyApp` now uses named futures for those layers, replaces an ended request body with an empty one, shares one buffer between the request id and its header values, and borrows the route label and the span name. A request body that has not ended is still counted against the limit, whatever length it reports.

**Allocations** (`--alloc-counting`, 2-second window, `ad52b04` and the change built in the same hosted job; [run 51198922575](https://github.com/ferrum-edge/ferrum-alloy/actions/runs/51198922575)); `plain` is unchanged:

| Cell | `plain` | `alloy` before → after | `alloy-logs` before → after | `alloy-diagnostics` before → after | `otel-sampled` before → after |
|---|---:|---:|---:|---:|---:|
| `small` / `h1` | 15 | 48 → 35 | 58 → 45 | 74 → 54 | 78 → 66 |
| `small` / `h2c` | 13 | 48 → 34 | 58 → 44 | 74 → 53 | 79 → 66 |
| `small` / `h1-tls` | 18 | 51 → 38 | 61 → 48 | 77 → 57 | 81 → 69 |
| `large` / `h1` | 16 | 50 → 37 | 60 → 47 | 78 → 58 | 80 → 68 |
| `stream` / `h1` | 14 | 49 → 36 | 59 → 46 | 75 → 55 | 79 → 67 |

**Instructions** (Callgrind, `small`, one thread, per request): the composed router in process with spans disabled went from 21,427 to 19,912 (−7.1%), the bare router stayed at 5,702, and Alloy's server over HTTP/1.1, including a minimal raw client, went from 46,059 to 44,205 (−4.0%).

**Service CPU** (`small`, 12 interleaved rounds of 4 seconds per build, in each of three jobs on its own shared runner; median of the per-round after/before ratios, with the lowest and highest round):

| Runner CPU | `alloy` / `h1` | `alloy` / `h2c` | `plain` / `h1` (unchanged code) |
|---|---:|---:|---:|
| Intel Xeon 6975P-C | 0.967 (0.947 – 0.979) | 0.975 (0.948 – 1.000) | 1.003 (0.999 – 1.008) |
| Intel Xeon 6973P-C | 0.978 (0.948 – 1.014) | 0.947 (0.919 – 1.033) | 1.000 (0.927 – 1.034) |
| AMD EPYC 9V45 | 0.987 (0.963 – 1.007) | 1.008 (0.979 – 1.029) | 1.000 (0.931 – 1.032) |

The first runner shows about 3% less service CPU, clear of its noise. On the other two the difference is within the noise. These are shared runners, so the figures are diagnostic.

**What was measured:** every request in these cells is a `GET` without a body, over kept-alive connections. A request that sends a body still has it wrapped twice. The allocation and instruction figures come from commit `a66c960`, which also gave each connection its own shutdown token (one allocation per connection). The CPU table is a third arm, the same commit without that token, which is what was kept: the two did not differ beyond noise. All figures predate three later fixes, which drop the handler future as soon as it completes or its deadline is decided, box a smaller future for a refused body, and read the route once at headers. Their cost was not measured. The result lines of the run are in [`2026-12-22-hosted-request-allocations.txt`](../examples/bench/results/2026-12-22-hosted-request-allocations.txt). The CPU script printed one summary per build, so the single rounds are not kept, and the Callgrind probes were not added to the repository.

## Discarded run

An earlier sequential run went through all scenarios in order, 3 times, for 10 seconds each, then ran large-payload and h2c variants once. Its load average was around 17 on 10 cores. `plain` fell from 178k to 77k requests/s between the first and third repetitions, and single runs contradicted each other; for example, `otel-sampled` with the large payload appeared faster than `plain`.

That data is kept in `examples/bench/results/2026-09-26-macos-m4-discarded-high-load.jsonl` for transparency and must not be quoted. That run therefore has no valid large-payload or h2c measurement; the [calibration](#calibration-2026-10-31) measures both.

## Not measured

- CPU models other than AMD EPYC 7763: the [calibration](#calibration-2026-10-31) gave them too few runs, so the gate does not check them.
- Diagnostic report retrieval under load (#13): `alloy-diagnostics` measures retention with diagnostics authorized; no cell retrieves reports.
- Behavior behind Ferrum Edge.
- A dedicated Linux benchmarking host. None is planned (#15 closed as not planned on 2026-11-04); every hosted measurement is from shared GitHub-hosted VMs and is diagnostic only.
- Long-duration stability and tail latency beyond p99.9.
