# Parity coverage and regression report

Report version: `1.0`

This is not a completion percentage. A green pair means the reference
and candidate produced identical exit status, stdout and stderr for that
exact input in the recorded environment.

## Behaviour gate

- Cases: 11
- Pairs: 55
- Green: 55
- Red: 0
- Modes: interpreter, baseline, dfg, ftl, auto

| mode | green | red |
| --- | ---: | ---: |
| auto | 11 | 0 |
| baseline | 11 | 0 |
| dfg | 11 | 0 |
| ftl | 11 | 0 |
| interpreter | 11 | 0 |

## C clients

- Paired clients matched: 13

## Tier entries

| mode | cases | cases with entries | total entries |
| --- | ---: | ---: | ---: |
| auto | 11 | 1 | 461 |
| baseline | 11 | 1 | 460 |
| dfg | 11 | 1 | 933 |
| ftl | 11 | 1 | 966 |

## Test262 open rows

- Open rows: 387
- Gained since the prior run: 0
- Lost since the prior run: 0
- Unclassified: 0

| family | rows | gained | lost |
| --- | ---: | ---: | ---: |
| annexb | 5 | 0 | 0 |
| intl | 81 | 0 | 0 |
| language | 11 | 0 | 0 |
| temporal | 290 | 0 | 0 |

## Provenance

| artifact | sha256 |
| --- | --- |
| native_wrapper | `d3c87a64393af47185437a0d84f8e31b10afd3ae61b1c0c91202a554cf4a15ae` |
| native_binary | `2e8f9bb94a1877455baf72005265005db237ac7d001d605c3684b9d29f0910b1` |
| native_library | `0a796085301083dc5755048c80b9f8303251e3edc6843eaae3b8de604bdab094` |
| candidate | `ae139cdd5b88f957075e896bed36fba1afcc44d3111a73357eb8ea765a0bb06f` |
| candidate_library | `6848b2b7e984c01fe4364e2f2056dfad8ed482d54161c018fcf69a165d8fd708` |

- Source revision: `a50fdd5a6ef4ec738ef238be3b0d8f0eb696a8d0`
- Source dirty: False
- ICU: 78.3
- Unicode: 17.0
- CLDR: 48.0
- tz: 2026a
- tzdata sha256: `76f36b09780cd03f8d0576d0208813395e01bbc9bd861e9bdeadb4db35721fda`
