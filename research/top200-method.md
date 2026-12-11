# Top-200 method

The list in `top200.tsv` is a curated union, frozen on 2026-12-10 before the
per-area research began. It is not a single vendor ranking; no public ranking
covers Windows desktop software completely, and several download portals count
bundled installers rather than real installs.

Inputs, in order of weight:

1. **Ninite's curated Windows app directory** (`https://ninite.com/`). Ninite
   selects widely installed end-user apps and deliberately excludes runtimes,
   drivers and server software. Its app set was used as the popularity signal
   for consumer software.
2. **Chocolatey community repository download counts**
   (`https://community.chocolatey.org/packages`). The most-downloaded package
   pages were read through the OData feed; the top 240 package names were used
   as the second signal, especially for developer, enterprise and utility
   software that Ninite does not carry.
3. **Winget package presence** (`https://winget.run/`). Used as a tie-breaker
   and to confirm that a current Windows installer exists.

Inclusion rules:

- End-user applications with a downloadable Windows installer.
- No language runtimes, SDKs, redistributables, drivers, server products or
  Windows components.
- Duplicate product families count once (for example Microsoft 365, not every
  Office SKU).
- Ties go to the app present in more of the inputs; the remaining order is the
  Chocolatey download order.

Every row carries two independent package-repository search URLs so the reader
can confirm that the product exists and see its package metadata. The ranking
is our own work, not a copied list, and the final app-alternatives file is
research maintained in this repository.

## Limitations

- Chocolatey download counts include automated CI installs and package
  upgrades, so they over-weight developer tools.
- Ninite is curated rather than measured.
- Some vendor products (Norton, McAfee, Kaspersky) gate downloads behind an
  account and have no public winget package; their rows are verified from the
  vendor page instead.
- The list is frozen. New apps belong in a later revision, not in the middle of
  a research pass.
