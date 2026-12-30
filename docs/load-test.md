# Load tests

A load test runs a `.http` file with many virtual users at once. It reports requests per second, response times, and failures. No other tool is needed. Start one in the app, or with `bid-hero-mcp load`, whose exit code tells CI whether the API kept up.

```bash
bid-hero-mcp load orders.http --users 50 --duration 60s --max-p95 500
```

It **really sends all the requests**, as fast as the server answers. Test only servers you may load, and avoid production.

## In the app

Right-click a collection or a request and choose **Load Test**. Set the users, the time, and the limits, then click **Start**. The two charts show each second; the numbers above them and the table cover the whole test so far. At the end you see PASS or FAIL and why.

- The fields start with the `# @load` lines of the file. **Save to file** writes them back.
- The test uses the saved file, so BidHero asks you to save changes first.
- For any host other than this computer, a system dialog asks before every test. It names the hosts, the users, and the time. An AI agent that controls the app cannot answer it.
- A host that is known only during the test, because an earlier response contains it, is refused. Put it in the URL or in a variable.
- One test runs at a time, and none while BidHero is recording. Closing the window stops the test.
- Results are not kept. Closing the window or starting again clears them.

## The file is the test

Each user sends the requests from top to bottom, then starts again. `{{ }}` variables, `# @extract`, `# @assert`, and authentication work as usual. `# @load` lines above the first request set the defaults:

```http
@baseUrl = http://localhost:3000
# @load users = 50
# @load duration = 60s
# @load max-p95 = {{maxP95}}

### Login
POST {{baseUrl}}/login
# @extract token = json.token

{"email": "user{{$user}}@test.local", "password": "{{password}}"}

### Create order
POST {{baseUrl}}/orders
Authorization: Bearer {{token}}
# @assert status == 201

{"id": "{{$uuid}}", "note": "loop {{$loop}}"}
```

- `{{$user}}` is the number of the user and `{{$loop}}` the number of its round, both from 1. They exist only in load tests.
- Extracted values such as `{{token}}` belong to one user and one round.
- `> {% %}` scripts run as in the Collection Runner, but not after a request that has already failed. Values from `client.global.set` belong to one user and one round too. `client.log` is ignored.
- Only HTTP and GraphQL requests can be tested.

## Options

Each of the first six can also be a `# @load` line. The command line wins.

| Option | Default | Allowed |
|---|---|---|
| `--users <n>` | 10 | 1 to 500 |
| `--duration <time>`, without the ramp | `30s` | `1s` to `10m` |
| `--ramp <time>`: start the users one after the other | `0s` | up to `5m` |
| `--timeout <time>` for each request | `30s` | `1s` to `60s` |
| `--max-p95 <ms>`: fail if 95% of the responses are not this fast | `none` | |
| `--max-errors <percent>`: fail if more requests fail | `1` | 0 to 100 |
| `--allow-host <host>`, can be repeated | this computer only | exact host names |
| `--index <n>`: test one request | all | from 0 |
| `--env <name>` | none | |
| `--json` | a table | |

Without `--allow-host`, only `localhost`, `127.0.0.1`, and `::1` can be tested. The host is checked again before every request, and redirects to other hosts are not followed. A `.http` file cannot allow a host, so one from someone else's repository cannot aim a load test.

Exit code: 0 passed, 1 a limit was missed, the test was stopped with Ctrl+C, or it could not run, 2 wrong usage.

## Reading the result

- **p50, p95, p99**: half, 95%, and 99% of the responses were at least this fast. A request that times out counts with its full waiting time.
- **Failed**: no response, a status of 400 or more, a failed `# @assert` or `client.test`, or a script with an error. The user then skips the rest of that round, because later requests may need its values.
- The ramp is not measured. Requests still running 5 seconds after the end are cut off and counted separately.
- After a request without any response, the user waits 0.1 seconds, so a server that is down is not flooded.
- The next request waits for the previous response. The result answers "what if 50 people use it at once", not "what if 300 requests arrive every second".
- All load comes from one computer. If it is too busy to measure well, the result has a warning.
- The time of `> {% %}` scripts is not part of the response times. But a user sends the next request only after the script ends, so heavy scripts lower the requests per second. The result has a warning when users spend more than 10% of their time on scripts. `# @extract` and `# @assert` are much cheaper.
- A script that runs for more than 5 seconds ends the test with an error, because it cannot be interrupted.
- A `{{ }}` without a value is reported before the test starts. After a request with a script it becomes a failure during the test instead, because the script might have set it.
- An OAuth2 token is fetched once before the test, and its host has to be allowed too. If it expires during the test, requests fail with 401.

## For AI agents

The `load_test` MCP tool does the same with at most 100 users and 60 seconds including the ramp, and answers when the test is over. Only the user can allow other hosts, in the MCP configuration:

```json
"env": { "BIDHERO_LOAD_HOSTS": "api.staging.example.com" }
```

An agent that can run shell commands can also pass `--allow-host` itself. Look at such a command before you approve it. `--read-only` turns off both the command and the tool.
