# Interactive browser

The browser needs a terminal; fixtures run with stdin and stdout redirected.

## Plain rxv without a terminal prints help

```console
$ rxv
? 2
```

`stderr`:

```text
Fetch papers, sources and metadata from arXiv on the command line

Usage: rxv [COMMAND]

Commands:
  get     Download a paper's PDF or source
  view    Show titles, authors and abstracts in input order
  cite    Print arXiv's BibTeX entry for a paper
  search  Search arXiv for papers
  feed    List the latest announcements in an arXiv category
  serve   Serve arXiv over authenticated local JSON and MCP endpoints
  help    Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help (see more with '--help')
  -V, --version  Print version
```

## Interactive output conflicts with JSON

```console
$ rxv search x -i --json
? 2
```

`stderr`:

```text
error: the argument '--interactive' cannot be used with '--json'

Usage: rxv search --interactive <QUERY>

For more information, try '--help'.
```

## Interactive view conflicts with the web page

```console
$ rxv view 2005.12345 -i --web
? 2
```

`stderr`:

```text
error: the argument '--interactive' cannot be used with '--web'

Usage: rxv view --interactive <ID>...

For more information, try '--help'.
```

## -i without a terminal is an error

```console
$ rxv feed gr-qc -i
? 1
```

`stderr`:

```text
error: the interactive browser needs a terminal
```
