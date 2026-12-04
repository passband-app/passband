# Sender research ("Who is this?")

When a stranger writes something that reads as genuinely personal ("I loved
your talk at X", "we met at Y"), the owner's first question is whether the
person is real. Sender research answers it on the contact card: one model call
with Anthropic's web search tool checks who the sender says they are, and the
card shows what it found.

Code: `crates/squelch-core/src/triage/research.rs` (the input, the call, the
output, the caps), `store/sqlite/sender_research.rs` (the table),
`sync/sender_research.rs` (the automatic round),
`crates/squelch-api/src/sender_research.rs` (the routes), and
the "Who is this?" section of `passband/Sources/Passband/Views/ContactCard.swift`.

## When it runs

- **Automatically**, only for cold outreach written personally for the owner
  that triage is UNSURE they want, behind the hidden `research` tenant
  feature (`features::RESEARCH`, off by default; ticked per tenant on the
  admin page). When a triage decision on a FRESH ARRIVAL (the job's
  `arrival_eligible`; never a backfill or a revisit of old mail) commits with
  an `outreach` assessment that is `worth_research()` (shape `personal`,
  wanted `unsure`, not `carried` from an earlier first contact; see
  `OutreachAssessment` in `triage/decision.rs`), the worker queues the
  sender. The refine lane runs at most one queued sender a round, the NEWEST
  first (a sender put back in the queue goes after one not yet tried), gated
  like every other model spend there, under `[research] auto_daily_cap`
  (default 20) automatic runs per account per UTC day. A sender still waiting
  three days after triage queued them is dropped unrun.
  Without the feature nothing is queued and the round does nothing.
- **On demand**, from the contact card's button, for any sender, feature or
  not: `POST /client/person/research?addr=`. It runs once and answers with the
  result; when an automatic run on that sender is already in flight it
  answers `running` at no cost and the card polls until it finishes. These
  count toward spend but never against the automatic cap; they have a runaway
  guard of their own, `on_demand_daily_cap` (default 50).

`GET /client/person/research?addr=` reads what is stored and never runs
anything. Its `can_run` says whether a `POST` would run a NEW lookup now
(`research::can_run`, the same checks `POST` makes: nothing stored stands, the
cap is not spent, nothing is paused). The card offers "Look again" beside an
expired result on that field alone, so the policy is not copied into a client.

## The cache

One row per (account, sender) in `sender_research`. A `done` result stands for
`cache_days` (default 90): inside that window neither trigger researches the
sender again, and the card shows the stored result. An `unavailable` or
`failed` result stands for a day against triage and for fifteen minutes
against the owner's click, so a transient failure does not cost the button for
a day. A run in flight blocks a second one (a second click pays nothing) until
it is fifteen minutes old. A queued row blocks a second automatic request but
not the owner, who asked now. A `done` row whose stored result no longer
decodes is no result: it blocks nothing and reads as `none`.

A row is marked `running` before its call, and every way out of a run records
an outcome on it: a store error after the claim finishes it `failed`
(`interrupted`) before the error is returned. A row a restart left `running`
is reported by `GET` as `none` once it is stale (as is a failure past its
retry window), so the card's spinner stops and the button comes back. If it
was an AUTOMATIC run, the next claim also puts it back in the queue, with the
age it had, because triage queues a sender only once. That happens once per
sender: a second run that never finishes is settled `failed` (`interrupted`).

Every run has a random `run_id`, written on its row when it starts. Only the
run whose id is still there may finish the row or put it back, so a run that
comes back after a newer one replaced it writes nothing.

## What the call is told

Only structured fields about the sender, built by `ResearchSubject::new`: the
display name their mail carried, the address, its domain, and the role and
organization triage read from the pitch (`claimed_role`,
`claimed_organization`). Each is neutralized (`triage::text::neutralize`),
folded to one line and truncated, then sent as JSON inside an untrusted fence.

The subject also carries whether the sender's mail authenticated (see
"Verified"). That field is the application's: it is never serialized, so the
request is the same either way.

Never the email's body or subject, and never anything about the owner (their
name, address or company). A pitch is text its sender wrote, and a web search
is an action taken on the owner's behalf: nothing in the pitch beyond who it
claims to be from may shape what is searched. A test sends a pitch whose
subject and body carry canary words through the whole path and asserts none
reaches the request.

The owner's own address is never researched.

## What comes back

The model answers through a submission tool (`submit_sender_research`) rather
than a JSON body, because a request with a server tool cannot also ask for
strict structured output. The answer is a fixed shape:

- `who`: one short line on who the sender appears to be.
- `organization`: `name`, `website`, `what_it_does`, `size_hint`, each nullable.
- `checks`: each claim with `confirmed`, `contradicted` or `not_found`.
- `verdict`: `verified`, `plausible`, `unverified` or `suspicious`.
- `sources`: URLs.

`research::validate` holds it to its bounds, whatever the model wrote:

- **A search stands behind it.** When the provider reports no search and no
  search returned a URL, the run is `failed` (`no_search`) and can be retried
  like any failure. Both are read because a gateway may drop the usage field:
  a returned URL proves a search ran, so an answer that has one is as good
  without the count, and may be `verified`.
- **Text** is cut to length and stripped of control, bidi, zero-width and
  other unseen characters. A `who` with nothing left to read fails the run.
- **URLs** are http(s) only and never carry userinfo. A source is kept only
  when one of the call's own searches returned it (compared ignoring a
  trailing slash), at most six; there are at most eight checks.
- **The organization's website** is the model's to write, so it is kept only
  when its host is the host of a URL a search returned, or is the sender's
  own (`www.` ignored). One kept only for being the sender's own is reduced to
  its origin, and is dropped when that host belongs to no one organization.

## Verified

`verified` is the model's word, and `validate` caps it at `plausible` unless
the evidence backs all of these:

- **The sender's newest mail authenticated** (`messages.auth_pass = 1`; NULL
  and 0 both mean no, and so does having no mail). It is their newest inbound,
  non-spam message in this account, so an old genuine one cannot vouch for a
  newer one. The newest by date and the last one stored must both pass: the
  date comes from a header the sender writes. When two share a date, the one
  that did not authenticate is the one read. Only Gmail's verdict is
  recognized today, so a sender in an Outlook or IMAP mailbox is never more
  than `plausible`.
- **A source survived**, so a search ran, and at least one check is
  `confirmed`.
- **One organization's domain holds** the sender's address, the website, and a
  page a search returned. The domain is the registrable one under the full
  Public Suffix List (`ghost::organisation_domain`), which excludes freemail,
  mail relays and shared tenants. `research/platforms.rs` adds hosted
  profiles, newsletters, site builders, forms, event sites and similar, where
  one domain is many people. A host on that list never matches, even for the
  platform's own staff. The list applies to research only; `ghost`'s also
  drives calendar and first-contact behavior and is not widened by it.

Even then it means only that. The card labels it "org domain matches", and its
help text says it does not prove who wrote the mail.

## What the card is given

A search can confirm that a person exists. It cannot confirm that this sender
is that person. `research::serve` is the only way a stored result reaches the
card, and the application, never the model, says what it shows about the
address:

- `address: "domain_match"` when the stored result is `verified` AND the
  sender's newest mail authenticates NOW. The check is made again on every
  read, so newer mail that fails it takes a stored match away at once.
- `address: "not_shown"` otherwise, WHATEVER verdict the model chose. A stored
  `verified` is then served as `plausible`, and every `confirmed` check as
  `public`: a page says this about the person or organization named, and
  nothing ties the address to them. `contradicted` and `not_found` stay as
  they are, and so do the organization, the facts and the sources.

"Not shown" is not "contradicted". A freemail address contradicts nothing by
itself. When the address is not shown to match, the card says so first, heads
what follows as being about who the sender names, and draws no green check.

## Trust boundaries

Everything research returns is UNTRUSTED. It is stored and shown to the human,
and nothing else:

- It is never read by triage and never placed in any prompt.
- It is never treated as an instruction.
- It never crosses to `/mcp`. Like the relationship ledger and the owner
  profile (docs/UNDERSTANDING.md §2.2), it is human door only;
  `crates/squelch-mcp/tests/research_never_crosses.rs` walks every agent door tool
  over a mailbox whose research carries canary words, and checks the agent
  door's source names none of research's store calls.

## Provider and gateway

Research runs the investigation model (the agent's, else stage 2's), qualified
for a gateway exactly as the profile pass is, with the web search tool
(`[research] web_search_tool`, `max_uses` `max_searches`, default 5).

The default tool is `web_search_20250305`, the basic one. It is the most
widely supported version, but not every platform a gateway may route to
supports it, so a gateway has to send research to one that does (anything else
answers with a refusal, below). It is eligible for zero data retention, and
each search is a direct call whose results arrive as top-level
`web_search_tool_result` blocks. `web_search_20260209` (and later) adds
dynamic filtering: the model runs its searches from a code execution container
the API provisions. Older models and some platforms reject it, and it is not
ZDR eligible. It can still be configured, and the parser reads its results,
which arrive in the same `web_search_tool_result` blocks with a `caller`
field beside the code execution's own blocks; an error result (an object, not
a list) contributes no URLs. Either version can end a call with `pause_turn`
when the server-side loop pauses; it is not resumed (one bounded call is the
whole budget) and is recorded `failed`. So is a call that ends without the
submission (`missing_research_submission`) or with a malformed one
(`invalid_research_submission`).

On the OpenAI wire there is no such tool: research is recorded `unavailable`
without a request.

**A refusal pauses research for an hour.** When the endpoint refuses a request
(400, 401, 402, 403 or 404: a gateway that does not pass the tool, or a key or
model it does not admit), no request of either trigger is made for one hour
from the refusal, across midnight too. The time is kept in `app_settings`
(`sender_research_refused_at`). During the pause:

- The automatic round claims nothing, and the queue keeps its rows and their
  ages. The round that met the refusal puts its own sender back, because a
  refusal is about the endpoint and not the sender. The retries are bounded:
  at most one request an hour, each charged to the daily cap before it is sent
  and never given back, and none more than three days after triage queued
  that sender. If the time cannot be stored, the sender is not put back and is
  recorded `unavailable`.
- A click answers `paused`. It writes and charges nothing, so any sender can
  be looked up once the pause ends. The click that met the refusal leaves its
  row `unavailable`, which by then has stopped blocking a retry.

## Spend

Usage is billed to the `research` category of the usage ledger, priced at the
investigation model's rates (`metrics::runs_investigation_model`), so its
TOKENS show on `/client/usage` beside the other lines. The provider also
charges $10 per 1,000 web searches. **`/client/usage` and the daemon's other
spend estimates leave that out**: the ledger holds only calls and tokens. The
search count the provider reported for a sender's latest run is on their row
(`web_searches`, zero when the count was not reported). Hosted tenants call
through the gateway, whose per-tenant budget covers research like every other
call.

## Config

`[research]` in the config file, no env var: `enabled`, `auto_daily_cap`,
`on_demand_daily_cap`, `cache_days`, `max_searches`, `web_search_tool`,
`effort` (default `low`). `enabled = false` turns off both triggers; the
`research` feature gates only the automatic one.

## Checking it live

The tests run against a loopback provider. A live check needs a configured
Anthropic key (or a gateway that passes the web search tool), a mailbox with
the `research` feature ticked, and one invented cold pitch that triage is
unsure about: confirm the row
goes `done`, `web_searches` is nonzero (if the gateway passes usage through),
the sources are pages the search returned, and `/client/usage` shows a `research` line.
