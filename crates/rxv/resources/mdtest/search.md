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
