# Get

## An existing PDF is not overwritten

`2005.12345.pdf`:

```text
already here
```

```console
$ rxv get 2005.12345
? 1
```

`stderr`:

```text
error: 2005.12345.pdf already exists; pass --force to overwrite
```

## An existing output file is not overwritten

`paper.pdf`:

```text
already here
```

```console
$ rxv get hep-th/9711200 -o paper.pdf
? 1
```

`stderr`:

```text
error: paper.pdf already exists; pass --force to overwrite
```

## Old-style ids are saved with an underscore

`hep-th_9711200v2.pdf`:

```text
already here
```

```console
$ rxv get arXiv:hep-th/9711200v2
? 1
```

`stderr`:

```text
error: hep-th_9711200v2.pdf already exists; pass --force to overwrite
```
