# View

## Web opens the abstract page through $BROWSER

```console
$ BROWSER=echo rxv view arXiv:2005.12345 --web
```

`stdout`:

```text
https://arxiv.org/abs/2005.12345
```

## Web keeps the version and old-style ids

```console
$ BROWSER=echo rxv view https://arxiv.org/pdf/hep-th/9711200v2.pdf --web
```

`stdout`:

```text
https://arxiv.org/abs/hep-th/9711200v2
```

## Any arxiv.org paper URL is an ID

```console
$ BROWSER=echo rxv view arxiv.org/html/2005.12345v1/ --web
```

`stdout`:

```text
https://arxiv.org/abs/2005.12345v1
```

## A failing browser is an error

```console
$ BROWSER=false rxv view 2005.12345 --web
? 1
```

`stderr`:

```text
error: `false` failed to open https://arxiv.org/abs/2005.12345 (exit status: 1)
```

## JSON and web conflict

```console
$ rxv view 2005.12345 --json --web
? 2
```

`stderr`:

```text
error: the argument '--json' cannot be used with '--web'

Usage: rxv view --json <ID>...

For more information, try '--help'.
```

## Web takes exactly one ID

```console
$ BROWSER=echo rxv view 2005.12345 hep-th/9711200 --web
? 2
```

`stderr`:

```text
error: --web requires exactly one ID
```
