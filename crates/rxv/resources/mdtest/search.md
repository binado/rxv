# Search

## A limit of zero is a usage error

```console
$ rxv search ti:diffusion --limit 0
? 2
```

`stderr`:

```text
error: invalid value '0' for '--limit <LIMIT>': 0 is not in 1..=2000

For more information, try '--help'.
```

## A limit above the maximum is a usage error

```console
$ rxv search ti:diffusion --limit 2001
? 2
```

`stderr`:

```text
error: invalid value '2001' for '--limit <LIMIT>': 2001 is not in 1..=2000

For more information, try '--help'.
```

## A blank query is a usage error

```console
$ rxv search '  '
? 2
```

`stderr`:

```text
error: invalid value '  ' for '<QUERY>': the search query is blank

For more information, try '--help'.
```

## Help explains the query syntax

```console
$ rxv search --help
```

`stdout`:

```text
Search arXiv for papers.

Use native arXiv query syntax, such as 'cat:cs.LG AND ti:diffusion': https://info.arxiv.org/help/api/user-manual.html#51-details-of-query-construction

Text output lists each paper with an ID you can pass to view or get: as a table in a terminal, otherwise as one tab-separated `ID<TAB>title` line per paper.

Usage: rxv search [OPTIONS] <QUERY>

Arguments:
  <QUERY>
          arXiv search expression

Options:
      --limit <LIMIT>
          Maximum number of results (1–2000)
          
          [default: 50]

      --sort-by <SORT_BY>
          Rank matches by relevance, first submission, or latest revision
          
          [default: relevance]
          [possible values: relevance, submitted, updated]

      --sort-order <SORT_ORDER>
          Direction of the sort
          
          [default: desc]
          [possible values: asc, desc]

      --json
          Print an array of paper metadata as JSON

  -i, --interactive
          Browse the results in the interactive TUI

  -h, --help
          Print help (see a summary with '-h')
```
