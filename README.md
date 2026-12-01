# rxv

A CLI for fetching papers, sources and metadata from arXiv.

## Installation

```sh
cargo install --path crates/rxv
cargo install --path crates/rxv --no-default-features   # without the interactive browser
```

## Usage

```sh
rxv get 2005.12345                      # download the latest PDF to ./2005.12345.pdf and print the path
rxv get hep-th/9711200v2 -t source      # source as served: ./hep-th_9711200v2.tar.gz (or .gz, .pdf)
rxv get arxiv.org/abs/2005.12345 -o papers/   # into a directory; -o FILE also works
rxv get 2005.12345 -o - | zathura -     # stream to stdout
rxv view 2005.12345                     # title, authors, dates, journal, DOI, abstract
rxv view arXiv:2005.12345v2 --json      # stable metadata fields for scripts
rxv view 1602.03837 1706.03762v2 --json  # array in input order
rxv view arxiv.org/html/2005.12345v1    # any arxiv.org paper URL works as the ID
rxv view 2005.12345 --web               # open the abstract page ($BROWSER, else the system default)
rxv cite 1706.03762v2 >> references.bib # append arXiv's BibTeX entry
rxv search 'cat:cs.LG AND ti:diffusion' # search by category and title
rxv search 'ti:diffusion' --sort-by submitted --sort-order desc
rxv feed cs.LG                         # latest category announcements
rxv feed cs.LG --json                  # announcements as JSON
rxv                                     # interactive browser
rxv feed gr-qc -i                       # browse a feed (also search -i, view -i)
```

IDs are new style (`2005.12345`) or old style (`hep-th/9711200`), optionally versioned (`v2`) or prefixed with `arXiv:`, or arxiv.org URLs (`abs`, `pdf`, `html`, `src`, `e-print` or `format` pages, scheme optional), so a link pasted from the browser works. Unversioned IDs mean the latest version. Run `rxv <command> --help` for options. Exit codes: 0 ok, 1 error, 2 usage.

## Interactive browser

Press `:` to open the full-width command palette. Each row shows the command, its shortcuts, and a description. Type to narrow the list, use `↑`/`↓` to highlight a suggestion (wrapping at the ends), and press `Tab` to complete it. `Enter` runs the typed command and `Esc` closes the palette. `←`/`→` and `Home`/`End` move the cursor in the command or title filter.

| Command | Shortcut | Action |
|---|---|---|
| `search <query>`, `feed <category>`, `view <id>...` | | Load search results, announcements, or specific papers |
| `next-row` / `previous-row` | `j` / `k` | Move the selection, wrapping at the ends |
| `select-down` / `select-up` | `↓` / `↑` | Move the selection |
| `first-row` / `last-row` | `gg` / `G` | Jump to the first or last row |
| `next-tab` | `Tab` | Cycle through Regular, Cross-listings and Replacements in an announcement feed |
| `scroll-down` / `scroll-up` | `Ctrl-d` / `Ctrl-u` | Scroll the abstract |
| `filter` | `/` | Filter titles (`Enter` keeps, `Esc` clears) |
| `download-pdf` | `p` | Download the PDF into the current directory. Run again to show the path. |
| `redownload-pdf` | `P` | Replace an existing file or retry a failed download |
| `copy-id` / `copy-bibtex` | `y` / `b` | Copy the ID or BibTeX entry (OSC 52) |
| `open-web` | `w` | Open the abstract page |
| `quit` | `q` / `Ctrl-c` | Quit (asks first while downloads run) |

## Features

- Downloads stream to a temporary file next to the destination and are renamed at the end, so an interrupted download leaves nothing behind
- Existing files are never overwritten without `--force`
- Source is saved byte for byte, with the extension matching its format (gzipped tar bundle, single gzipped file or PDF)
- `view --json` prints a stable set of fields: `id`, `title`, `authors`, `abstract`, `published`, `updated`, `primary_category`, `categories`, `comment`, `journal_ref`, `doi`, `abs_url`, `pdf_url`
- `search` returns up to 50 matches by relevance by default. Set `--limit`, `--sort-by` or `--sort-order` to change the results. Output is an ID and title per row, tab-separated when piped. `--json` has the same fields as `view --json`. Queries use [arXiv query syntax](https://info.arxiv.org/help/api/user-manual.html#51-details-of-query-construction)
- `feed` lists the latest category announcements in arXiv's order, with the versioned ID, title and kind
- `view` fails without printing metadata if any ID is missing. `view --web` takes exactly one ID.
- `cite` prints arXiv's BibTeX export as served. Update existing `\cite{arXiv:...}` references to use arXiv's citation keys.

## Local server

The CLI and TUI start a shared metadata server on demand. Background servers exit after 5 idle minutes.

| Command | Action |
| --- | --- |
| `rxv server start` | Ensure a background server is running |
| `rxv server status` | Check server readiness |
| `rxv server stop` | Request graceful shutdown |
| `rxv serve` | Run the server in the foreground without an idle timeout |

Start, status, and foreground serve print the discovery file path when the server is ready. The file holds the loopback address and bearer token.

## Local JSON API

```sh
server=/path/printed/by/rxv/server.json
jq -r '"header = \"Authorization: Bearer \(.token)\""' "$server" |
  curl --config - "http://$(jq -r .address "$server")/v1/feeds/cs.LG"
```

| GET route | Response |
| --- | --- |
| `/v1/papers?ids=1602.03837,hep-th%2F9711200v2` | Paper metadata in requested order |
| `/v1/search?q=cat%3Acs.LG&start=0&limit=50` | One page of papers, with upstream feed and pagination metadata |
| `/v1/feeds/cs.LG` | Latest announcements with feed metadata |

Search also accepts `sort_by` (`relevance`, `submitted`, `updated`) and `sort_order` (`asc` or `desc`), and rejects unknown parameters. All routes require the bearer token. Use `RXV_RUNTIME_DIR` to select a private directory and set it consistently across clients that should share a server.

## MCP

Keep `rxv serve` running in the foreground and configure your MCP client for Streamable HTTP at `http://<address>/mcp` with the header `Authorization: Bearer <token>`. Read both values from the printed `server.json` path. A restarted server has a new token and usually a new address.

If a server is already running, use `rxv server status` to find its discovery file. To switch to foreground mode, run `rxv server stop` and let shutdown finish before running `rxv serve`.

| Tool | Arguments | Result |
| --- | --- | --- |
| `search_papers` | `q`, optional `start`, `limit`, `sort_by`, `sort_order` | A page of search results |
| `get_papers` | `ids` (1 to 100 IDs or URLs) | Paper metadata in request order |
| `list_announcements` | `category` | Latest category announcements |
| `get_paper_pdf` | `id` (ID or URL) | Saved PDF file |
| `get_paper_source` | `id` (ID or URL) | Saved submitted source file |

Downloads are saved byte for byte, up to 20 MiB per file, under `downloads/pdf` and `downloads/src` beside the discovery file (see `RXV_RUNTIME_DIR`). The result is structured content with `path`, `mime_type`, `size_bytes` and `url`; read the file at `path` to use it. Each artifact keeps its own file, so a PDF-only source is distinct from the rendered PDF, and a file already saved for that artifact and ID is returned without downloading again. Source can be a gzipped tar bundle, a gzipped single file, or a PDF. A response in any other format is an error.

Failed calls return the JSON API's `code` and `message`. Errors for an artifact include its direct arXiv URL when the ID is valid.

## Development

With Rust and [mise](https://mise.jdx.dev/) installed, run `mise install` in each clone to install prek and register the Git pre-commit hook. Run `mise run ci` for the full local checks or `mise tasks ls` to list tasks.

## Acknowledgements

The repository layout and mock HTTP server come from [bibx](https://github.com/binado/bibx).

## License

MIT, see [LICENSE](LICENSE).
