# RustyRAR Brand Guidelines v1.1

## Quick Reference
- **Primary Color:** `#9A3412` (Light) / `#F59E0B` (Dark) — Vault Copper
- **Secondary Neutral Ramp:** Warm Stone (`#F6F3EF` / `#FBF9F7` Light, `#0F0E0C` / `#1A1816` Dark, `#1C1917` / `#272421` Soft Gray)
- **Primary Font:** `'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif`
- **Monospace Font:** `'Cascadia Mono', 'Cascadia Code', Consolas, monospace`
- **Voice:** Direct, exact, calm, ad-free

## 1. Color Palette

### Primary Signal Colors
| Name | Light Hex | Dark Hex | Usage |
|------|-----------|----------|-------|
| Vault Copper | `#9A3412` | `#F59E0B` | Primary actions (Extract, Create Archive), progress bars, active row selection |
| On Signal | `#FFFFFF` | `#1C140A` | Text/icons inside primary filled controls |
| Signal Line | `#9A3412` | `#F59E0B` | Keyboard cursor outline, focused input borders |

### Semantic Status Colors
| Name | Light Hex | Dark Hex | Usage |
|------|-----------|----------|-------|
| Danger | `#B91C1C` | `#F87171` | Destructive actions, checksum or path errors |
| Danger Surface | `#FEE2E2` | `#3F1D1D` | Error banner background |
| Synced / Verified | `#15803D` | `#4ADE80` | Archive test pass, verified checksum, encrypted shield |
| Changed / Encrypted | `#A16207` | `#FBBF24` | Password-locked archive indicator |

### Neutral Surfaces & Ink
| Role | Light | Dark (Warm Near-Black) | Soft Gray |
|------|-------|------------------------|-----------|
| Frame / Ground | `#F6F3EF` | `#0F0E0C` | `#1C1917` |
| Paper / Sheet | `#FBF9F7` | `#1A1816` | `#272421` |
| Overlay / Dialog | `#FFFFFF` | `#24211E` | `#35312D` |
| Primary Ink | `#1C1917` | `#F5F0EB` | `#F5F0EB` |
| Hairline (`line`) | `rgba(28,25,23,0.09)` | `rgba(245,240,235,0.08)` | `rgba(245,240,235,0.09)` |
| Strong Line | `rgba(28,25,23,0.18)` | `rgba(245,240,235,0.15)` | `rgba(245,240,235,0.18)` |

## 2. Typography
- Tabular numerals (`font-variant-numeric: tabular-nums`) on all file sizes, packed sizes, compression ratios, speeds (MB/s), and elapsed timers.
- Sentence case everywhere. No tracked-out uppercase section headers, no exclamation marks in UI copy, no ellipses except on commands that open a dialog before acting (`Extract to…`, `New archive…`).

## 3. Logo & Mark
- Flat geometric archive-box mark with interlocking copper band and zipper latch, rendered in solid monochrome or Vault Copper `#9A3412` / `#F59E0B` without gradients, glows, or drop-shadows.

## 4. Voice & Tone
- **We Are:** Crisp, factual, responsive, predictable.
- **We Are Not:** Promotional, noisy, cluttered with upsells or fake telemetry.
- **Button Labels:** Verb + Object (`Extract here`, `Extract to…`, `Create archive`, `Test integrity`, `Cancel`).
- **Errors:** State exact archive/entry cause and next recovery action (`Incorrect password for secret.7z. Re-enter password or skip entry.`).
