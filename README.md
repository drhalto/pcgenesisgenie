# PCGenesis Genie

A read-only desktop front end for a school district's PCGenesis financial system. Genie reads the district's finance records with the signed-in Windows account and lets you search and browse them: vendors, claims, checks and wires, purchase orders, receivables, receipts, accounts and journal entries.

Genie never writes to the PCGenesis database. Entries leave as PCGenesis's own import files, which PCGenesis checks and posts itself.

**[Website](https://drhalto.github.io/pcgenesisgenie/)** · **[Download for Windows](https://github.com/drhalto/pcgenesisgenie/releases/latest)**

This is an early test build. It is not affiliated with or endorsed by the Georgia Department of Education.

## What it reads

- Accounts for this fiscal year and the two before
- Purchase orders, claims, checks, wire transfers, journal entries and receipts from the last 24 months, plus anything still open
- Vendor names, cities, phones and status

It does not read tax numbers, bank account numbers or balances, payroll or personnel. Records stay in memory and are gone when the app closes.

## Layout

- `crates/genie-core`: the engine. Connection, the fixed read-only queries, search, lists and record pages
- `crates/genie-dev`: a small local bridge for developing the screens in a browser
- `src-tauri`: the desktop shell
- `src`: the React screens
- `tools/make-test-db.py`: builds a made-up database in the PCGenesis layout for testing

## Develop

```
npm install
cargo run -p genie-dev -- --fixture
npm run dev
```

`--fixture` serves an invented district so no real data is needed.

## Test and build

```
cargo test -p genie-core
npx tauri build
```

## Release

Pushing a tag such as `v0.1.0` builds the installer and the portable exe on GitHub and publishes them as a release. The site in `site/` is published to GitHub Pages on every push to `main`.
