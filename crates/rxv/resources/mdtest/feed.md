# Category announcements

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

## The date option is rejected

```console
$ rxv feed cs.LG --date 2026-02-30
? 2
```

`stderr`:

```text
error: unexpected argument '--date' found

  tip: to pass '--date' as a value, use '-- --date'

Usage: rxv feed <CATEGORY>

For more information, try '--help'.
```
