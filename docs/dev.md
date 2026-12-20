# Development

## Checks

Every check has a recipe in the root `justfile`, run with [just](https://just.systems); CI calls the same recipes, so a check passes locally exactly when it passes in CI.
Run `just` to list them.

- `just static` runs every check CI runs, in CI mode: it fails on any finding and changes nothing.
- `just check` runs them all too, but lets lint and format fix what they can.
- `just rust`, `just python`, `just site` and `just trace` run one CI job's checks each.

Lint and format recipes fix in place by default and take a flag for CI mode, such as `just rust-format check=1` or `just python-lint fix=false`.

## Requirements traceability

`just trace` checks that every requirement in `requirements/` is covered, by the policy in `traceability/lobster.yaml`.
It runs the tests, and fails on a requirement without the evidence the policy asks for, on a tag that names an unknown requirement, or on a failing test.
The report is `traceability/report.html`; CI keeps it as the `traceability-report` artifact of each run.

- A test names the requirements it verifies in its doc comment: `/// Verifies: ika_rct_digital.reads, ika_rct_digital.writes`.
  Only a test that passed covers them.
- Code may name the requirements it implements in a plain comment, kept out of its docs: `// Implements: ika_rct_digital.setpoint_held`.

## Docs site

The README and the files in `docs/` are also the project's docs site, built with Astro from `site/`: one page and one tab per file.
A new page needs an entry in `site/src/pages/[...page].astro`, except in `docs/architecture/` and `docs/ideas/`: a file there becomes a page under that tab, and needs a link from `docs/architecture.md` or `docs/ideas.md`.
Link from one file to another with a relative path, such as `docs/status.md`, so the link works on GitHub; the site turns it into a link to the page.
To preview it locally, run `cd site && pnpm install && pnpm dev` and open <http://localhost:4321>.
`just site` checks and builds it, after `pnpm install`.

## Python checks

The Python tooling lives in the root `pyproject.toml`, managed with [uv](https://docs.astral.sh/uv/): ruff for linting and formatting, basedpyright in strict mode, and pytest.
Throwaway code in `spikes/` stays outside it, and `traceability/` holds the requirements tracing scripts.
