# TermBase Brand Icon Masters (`brand/icons/`)

Clean-room vector masters conforming strictly to `docs/DESIGN_SYSTEM.md` §1.1:

- **Color Contract (ZERO Blue-Grey):** All structural carbon and brushed silver surfaces use strictly pure-neutral `R = G = B` grayscale (`#121212`–`#F2F2F2`) accented exclusively with **TermBase Emerald** (`#4ADE80` / `#22C55E` / `#16A34A`).
- **Assets:**
  - `termbase-app-icon.svg` — `1024×1024` desktop / macOS squircle master with anodized carbon base (`#1A1A1A`), brushed silver-white outer rim (`#F2F2F2`), stacked vault chassis, and emerald prompt chevron (`>_`).
  - `termbase-app-icon-fullbleed.svg` — `1024×1024` full-bleed square master for OS-masked targets (`AppIcon.appiconset` iOS/iPadOS, MSIX tiles).
  - `termbase-icon-64.svg` — `64×64` optically simplified vector master for small desktop, Linux `hicolor` PNG/SVG icons, and favicons.
  - `termbase-tray-monochrome.svg` — `16×16` monochrome template vector (`currentColor`) for macOS menu bar, Linux symbolic tray, and Windows tray.
  - `termbase-wordmark-dark.svg` & `termbase-wordmark-light.svg` — horizontal brand lockups for dark and light pure-neutral backgrounds.

## Platform Export Pipeline (M3 / M4)

Derived raster/bundle outputs (`.icns`, `.ico`, Xcode `AppIcon.appiconset`, Linux `hicolor` PNGs) are generated directly from these clean-room SVG masters during platform packaging in Milestones 3 and 4.
