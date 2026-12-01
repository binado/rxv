# rxv

Fetch papers, sources and metadata from arXiv on the command line.

```sh
rxv get 2005.12345                # download the PDF to ./2005.12345.pdf
rxv get hep-th/9711200v2 -t source
rxv view 2005.12345               # title, authors, abstract; --json for scripts
rxv view 1602.03837 1706.03762v2 --json
rxv view 2005.12345 --web         # open the abstract page in the browser
rxv cite 1706.03762v2 >> references.bib  # append arXiv's BibTeX entry
rxv search 'cat:cs.LG AND ti:diffusion' --sort-by submitted
rxv feed cs.LG                    # latest category announcements
rxv feed cs.LG --json
rxv server start                  # start the background server
rxv server status                 # check readiness and find server.json
rxv server stop                   # request graceful shutdown
rxv serve                         # local JSON API and MCP over Streamable HTTP
```

Run `rxv <command> --help` for options. See the [repository](https://github.com/binado/rxv) for details.

MSRV is Rust 1.88. Licensed under MIT.
