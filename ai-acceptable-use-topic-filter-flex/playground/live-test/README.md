# Live test harness
Runs the same suites used for the test report against any gateway that hosts the policy in front of an
httpbin-style echo (`/anything/`). Python 3.10+, `pip install pyyaml`.

| Script | What it does |
|---|---|
| `gen_local_config.py` | writes the local Flex config from the starter catalogue (tier 1 on :8081, optional tier 2 on :8082 from env vars) |
| `suite.py <base-url>` | positive, negative, hack and documented-limit cases (52) |
| `exempt_suite.py <base-url>` | exemptions behind Client ID Enforcement; needs a clients file (`CLIENTS_FILE`, keys `exempt`/`regular` with `clientId`/`clientSecret`) |
| `extra.py <base-url> oracle\|load\|lat` | brute-force oracle, parallel load, latency |
| `t2_real.py <base-url>` | tier 2 against a real model: rephrased requests vs benign look-alikes |

Notes:
- An echo backend returns the request in its response, so with `scanResponses: true` request-side misses are
  caught on the way back. Use `scanResponses: false` for request-side numbers.
- `AS_CLIENT=<key>` adds that client's credentials to every request.
