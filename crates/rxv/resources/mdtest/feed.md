# Daily feeds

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
