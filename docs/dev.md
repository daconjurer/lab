# Development

## Docs site

The README is also the project's docs site, built with Astro from `site/`.
To preview it locally, run `cd site && pnpm install && pnpm dev` and open <http://localhost:4321>.

## Python checks

The Python tooling lives in the root `pyproject.toml`, managed with [uv](https://docs.astral.sh/uv/): ruff for linting and formatting, basedpyright in strict mode, and pytest.
Throwaway code in `spikes/` stays outside it.
To run the checks CI runs, use `uv run ruff check && uv run ruff format --check && uv run basedpyright`.
