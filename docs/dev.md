# Development

## Checks

Every check has a recipe in the root `justfile`, run with [just](https://just.systems); CI calls the same recipes, so a check passes locally exactly when it passes in CI.
Run `just` to list them.

- `just static` runs every check CI runs, in CI mode: it fails on any finding and changes nothing.
- `just check` runs them all too, but lets lint and format fix what they can.
- `just rust`, `just python`, `just site` and `just trace` run one CI job's checks each.

The Rust tests run with [cargo-nextest](https://nexte.st), which has to be installed.

Lint and format recipes fix in place by default and take a flag for CI mode, such as `just rust-format check=1` or `just python-lint fix=false`.

## Requirements traceability

The requirements are the TRLC records in `requirements/`; the Markdown beside them is generated with `just requirements`, and `just trace` fails if it is out of date.
A test's `Verifies:` tag also shows in that Markdown, so run `just requirements` after changing one.

`just trace` checks that every requirement in `requirements/` is covered, by the policy in `traceability/lobster.yaml`.
It runs the tests, and fails on a requirement without the evidence the policy asks for, on a tag that names an unknown requirement, or on a failing test.
The report is `traceability/report.html`; CI keeps it as the `traceability-report` artifact of each run, and [publishes the one for `main`](https://daconjurer.github.io/lab/traceability/) with the site.
It counts apart the requirements that are tested, tested but standing alone, and covered by review only; LOBSTER marks the last two as justified.

A test names the requirements it verifies in its doc comment; only a test that passed covers them:

```rust
/// Verifies: ika_rct_digital.reads, ika_rct_digital.writes
```

Code may name the requirements it implements in a plain comment, kept out of its docs:

```rust
// Implements: ika_rct_digital.temperature_held
```

## Docs site

The README and the files in `docs/` and `requirements/` are also the project's docs site, built with Astro from `site/`: one page per file, with a tab for the main ones.
A new page needs an entry in `site/src/pages/[...page].astro`, except in `requirements/`, and in `docs/architecture/`: a file there becomes a page under the Architecture tab, and needs a link from `docs/architecture.md`.
Link from one file to another with a relative path, such as `docs/status.md`, so the link works on GitHub; the site turns it into a link to the page.
To preview it locally, run `cd site && pnpm install && pnpm dev` and open <http://localhost:4321>.
`just site` checks and builds it, after `pnpm install`.

## Python checks

The Python tooling is one [uv](https://docs.astral.sh/uv/) workspace, with one lock, `uv.lock`: the root `pyproject.toml` holds ruff for linting and formatting, basedpyright in strict mode, pytest, and their config.
Each tool is a package of its own in the workspace: `traceability/` is `lab-traceability`, the requirements tracing commands the justfile runs.
`uv sync` installs them all.

Code that is deployed, such as the planned Prefect worker, is a uv project of its own with its own lock, outside the workspace, so its runtime versions do not follow the tools'.
So is each spike in `spikes/`, which the root checks also leave out.
