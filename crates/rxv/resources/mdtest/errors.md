# Errors

## Invalid identifier is a usage error

```console
$ rxv view 2005.123
? 2
```

`stderr`:

```text
error: invalid value '2005.123' for '<ID>': expected an arXiv ID like 2005.12345 or hep-th/9711200v2, optionally after arXiv:, or an arxiv.org URL like arxiv.org/abs/2005.12345

For more information, try '--help'.
```

## Unsupported URL is a usage error

```console
$ rxv get https://inspirehep.net/literature/451647
? 2
```

`stderr`:

```text
error: invalid value 'https://inspirehep.net/literature/451647' for '<ID>': expected an arXiv ID like 2005.12345 or hep-th/9711200v2, optionally after arXiv:, or an arxiv.org URL like arxiv.org/abs/2005.12345

For more information, try '--help'.
```

## Unknown artifact is a usage error

```console
$ rxv get 2005.12345 -a html
? 2
```

`stderr`:

```text
error: invalid value 'html' for '--artifact <ARTIFACT>'
  [possible values: pdf, source]

For more information, try '--help'.
```

## Unknown subcommand is a usage error

```console
$ rxv frobnicate
? 2
```

`stderr`:

```text
error: unrecognized subcommand 'frobnicate'

Usage: rxv <COMMAND>

For more information, try '--help'.
```
