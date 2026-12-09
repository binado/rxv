# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0](https://github.com/binado/rxv/releases/tag/rxv-core-v0.1.0) - 2026-12-09

### Added

- *(cli)* add server management commands ([#33](https://github.com/binado/rxv/pull/33))
- serve arXiv metadata and artifacts over MCP ([#25](https://github.com/binado/rxv/pull/25))
- add a shared arXiv metadata server ([#24](https://github.com/binado/rxv/pull/24))
- parse and display authors and abstracts in feed ([#22](https://github.com/binado/rxv/pull/22))
- *(search)* [**breaking**] add arXiv sort options ([#20](https://github.com/binado/rxv/pull/20))
- browse arXiv category announcements ([#19](https://github.com/binado/rxv/pull/19))
- interactive TUI for browsing papers ([#12](https://github.com/binado/rxv/pull/12))
- *(cite)* [**breaking**] use arXiv’s BibTeX export ([#11](https://github.com/binado/rxv/pull/11))
- *(cli)* add daily arXiv category feeds ([#6](https://github.com/binado/rxv/pull/6))
- *(cli)* add arXiv search, BibTeX export, and batch view ([#4](https://github.com/binado/rxv/pull/4))
- accept any arxiv.org paper URL as an ID
- scaffold rxv, a CLI for fetching papers and metadata from arXiv

### Other

- adopt Cargo workspace lints ([#37](https://github.com/binado/rxv/pull/37))
- *(core)* move download saving into Arxiv::save ([#9](https://github.com/binado/rxv/pull/9))
- *(core)* [**breaking**] use typed IDs for paper metadata ([#5](https://github.com/binado/rxv/pull/5))
