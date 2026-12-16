# tests/perf/perf.sh and tests/perf/serve-ab.sh on the development host (AMD Ryzen 9 3900X, 8 vCPU VM, 60 GiB, tmpfs, kernel 7.0.0-44).
# A = published v0.1.0 binary 45091f52...; B = v0.1.1 binary built from 398b881 (6cb28566...; production code = candidate except the F-2 date-parser fix).
# A local fuzz smoke ran concurrently during perf-v010; throughput numbers are indicative; the A/B alternates binaries under the same conditions.
