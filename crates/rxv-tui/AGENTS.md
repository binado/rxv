# AGENTS.md (rxv-tui)

The interactive browser, split Elm style:

- `input::on_key` maps a key to an `Action`, and `update::update` turns a `Msg` into state changes and a list of `Effect`s. Both are pure and unit-tested.
- `view::view` draws an `App` and nothing else. Layouts are tested with insta snapshots of a `TestBackend` (`mise run snap` to update them).
- `effect` carries out effects (network, threads, clipboard, browser) and sends replies back as `Msg`s. No state lives there.
