# Daily feeds

## A category containing spaces is a usage error

```console
$ rxv feed 'cs LG'
? 2
```

`stderr`:

```text
error: invalid value 'cs LG' for '<CATEGORY>': expected an arXiv category like cs.LG or hep-th

For more information, try '--help'.
```

## An empty category is a usage error

```console
$ rxv feed ''
? 2
```

`stderr`:

```text
error: invalid value '' for '<CATEGORY>': expected an arXiv category like cs.LG or hep-th

For more information, try '--help'.
```

## An invalid date is a usage error

```console
$ rxv feed cs.LG --date 2026-02-30
? 2
```

`stderr`:

```text
error: invalid value '2026-02-30' for '--date <DATE>': expected a date in YYYY-MM-DD format

For more information, try '--help'.
```
