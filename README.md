# rxv

A CLI for fetching papers, sources and metadata from arXiv.

## Installation

```sh
cargo install --path crates/rxv
```

## Usage

```sh
rxv get 2005.12345                      # download the latest PDF to ./2005.12345.pdf and print the path
rxv get hep-th/9711200v2 -t source      # source as served: ./hep-th_9711200v2.tar.gz (or .gz, .pdf)
rxv get arxiv.org/abs/2005.12345 -o papers/   # into a directory; -o FILE also works
rxv get 2005.12345 -o - | zathura -     # stream to stdout
rxv view 2005.12345                     # title, authors, dates, journal, DOI, abstract
rxv view arXiv:2005.12345v2 --json      # every field the arXiv API returns, for scripts
rxv view 2005.12345 hep-th/9711200v2 --json  # array in input order
rxv view arxiv.org/html/2005.12345v1    # any arxiv.org paper URL works as the ID
rxv view 2005.12345 --web               # open the abstract page ($BROWSER, else the system default)
rxv cite hep-th/9711200v2 >> references.bib
rxv search 'cat:cs.LG AND ti:diffusion' --limit 10 # search by category and title
```

IDs are new style (`2005.12345`) or old style (`hep-th/9711200`), optionally versioned (`v2`) or prefixed with `arXiv:`, or arxiv.org URLs (`abs`, `pdf`, `html`, `src`, `e-print` or `format` pages, scheme optional), so a link pasted from the browser works. Unversioned IDs mean the latest version. Run `rxv <command> --help` for options. Exit codes: 0 ok, 1 error, 2 usage.

## Features

- Downloads stream to a temporary file next to the destination and are renamed at the end, so an interrupted download leaves nothing behind
- Existing files are never overwritten without `--force`
- Source is saved byte for byte, with the extension matching its format (gzipped tar bundle, single gzipped file or PDF)
- `view --json` prints a stable set of fields: `id`, `title`, `authors`, `abstract`, `published`, `updated`, `primary_category`, `categories`, `comment`, `journal_ref`, `doi`, `abs_url`, `pdf_url`
- `search` prints an ID and title per result. `--limit` defaults to 10 and accepts 1–2000. `--json` returns an array with the same metadata fields as `view --json`. [arXiv query syntax](https://info.arxiv.org/help/api/user-manual.html#51-details-of-query-construction)
- `view` fails without printing metadata if any ID is missing. `view --web` takes exactly one ID.

## Development

With Rust and [mise](https://mise.jdx.dev/) installed, run `mise install` in each clone to install prek and register the Git pre-commit hook. Run `mise run ci` for the full local checks or `mise tasks ls` to list tasks.

## Acknowledgements

The repository layout, mdtest harness and mock HTTP server come from [bibx](https://github.com/binado/bibx).

## License

MIT, see [LICENSE](LICENSE).
