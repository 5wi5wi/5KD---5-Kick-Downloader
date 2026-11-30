---
name: 5KD — 5wi's Kick Downloader
description: High-contrast pure-black broadcast console aesthetic with electric Kick green telemetry.
colors:
  kick-green: "#00E701"
  kick-green-tint: "#001603"
  kick-green-hover: "#061A08"
  void-black: "#000000"
  console-surface: "#0D0E10"
  elevated-panel: "#15171A"
  hairline-border: "#1F2328"
  hover-border: "#2E343C"
  crisp-white: "#F4F6F8"
  slate-muted: "#8B949E"
  signal-failed: "#F87171"
  signal-canceled: "#FBBF24"
typography:
  title:
    fontFamily: "egui Proportional (System Sans-Serif)"
    fontSize: "15px"
    fontWeight: 700
    lineHeight: 1.25
  body:
    fontFamily: "egui Proportional (System Sans-Serif)"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.4
  label:
    fontFamily: "egui Monospace"
    fontSize: "12px"
    fontWeight: 700
    lineHeight: 1.2
rounded:
  sm: "4px"
  md: "7px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
components:
  button-primary:
    backgroundColor: "{colors.kick-green}"
    textColor: "{colors.void-black}"
    rounded: "{rounded.md}"
    padding: "6px 14px"
  button-secondary:
    backgroundColor: "{colors.elevated-panel}"
    textColor: "{colors.crisp-white}"
    rounded: "{rounded.md}"
    padding: "6px 12px"
  card-surface:
    backgroundColor: "{colors.console-surface}"
    rounded: "{rounded.md}"
    padding: "12px"
---

# Design System: 5KD — 5wi's Kick Downloader

## Overview

**Creative North Star: "The Broadcast Console"**

5KD is designed with a crisp, high-contrast studio hardware aesthetic built for precision and speed. Operating on a pure-black canvas (`#000000`) with stepped dark slate surfaces (`#0D0E10` and `#15171A`), the interface strips away visual noise so users can paste a URL, configure time slicing, and monitor real-time frame/duration telemetry at a glance.

The system follows strict 60-30-10 color discipline: neutral dark surfaces carry 90% of the viewport, while electric Kick green (`#00E701`) is reserved for primary actions, active navigation states, and live progress indicators.

**Key Characteristics:**
- Pure flat tonal layering with 1px hairline borders and zero drop shadows.
- Crisp, tactile, and mechanical component feel with compact 7px corners.
- Monospace telemetry readouts for frame counts, percentages, and timestamps.
- Dynamic UI zoom scaling (`100%`–`150%`) for high-DPI readability.

## Colors

A disciplined dark-mode palette anchored in pure black and punctuated by electric Kick green.

### Primary
- **Kick Green** (`#00E701`): Used for the geometric "5" brand mark, primary Download CTA, active progress bar fills, and active navigation highlights.
- **Kick Green Tint** (`#001603`): Subtle background fill for active sidebar tabs and selected states.
- **Kick Green Hover** (`#061A08`): Hover state background for green-tinted interactive elements.

### Neutral
- **Void Black** (`#000000`): Root application canvas (`BG_CANVAS`).
- **Console Surface** (`#0D0E10`): Primary card, sidebar, and container background (`BG_SURFACE`).
- **Elevated Panel** (`#15171A`): Secondary buttons, progress bar tracks, and raised interactive controls (`BG_ELEVATED`).
- **Hairline Border** (`#1F2328`): Default 1px structural divider and component stroke (`BORDER_SUBTLE`).
- **Hover Border** (`#2E343C`): Interactive border highlight on hover (`BORDER_HOVER`).
- **Crisp White** (`#F4F6F8`): Primary readable text and active icons (`TEXT_PRIMARY`).
- **Slate Muted** (`#8B949E`): Secondary labels, metadata, and inactive navigation items (`TEXT_MUTED`).

### Semantic
- **Signal Failed** (`#F87171`): Error states and failed download indicators.
- **Signal Canceled** (`#FBBF24`): Canceled or paused warning states.

### Named Rules
**The 10% Signal Rule.** Kick Green (`#00E701`) is strictly reserved for primary actions, brand identity, and active progress telemetry—never for large background fills.

## Typography

**Display / Body Font:** System Sans-Serif (`egui::FontFamily::Proportional`)
**Label / Telemetry Font:** System Monospace (`egui::FontFamily::Monospace`)

**Character:** Clean, utilitarian, and legible at compact desktop sizes, pairing neutral proportional UI text with tabular monospace figures for live download telemetry.

### Hierarchy
- **Title** (Bold, `15px`, `1.25` line-height): Section headers and modal/tab titles.
- **Body** (Regular, `12.5px`, `1.4` line-height): Standard UI copy, button labels, and queue item titles.
- **Label / Telemetry** (Bold Monospace, `12px`, `1.2` line-height): Live percentage readouts (`0.0%`–`100%`), `HH:MM:SS` timestamps, and frame counters.

### Named Rules
**The Tabular Telemetry Rule.** All dynamic numeric readouts (percentages, frame counts, durations, speeds) must use `FontFamily::Monospace` so numbers never jitter during live updates.

## Layout

Fixed-chrome desktop layout with a persistent left navigation sidebar (`Downloads`, `Terminal`, `Completed`, `About`) and a scrollable main content canvas. Spacing follows a compact `4px` / `8px` / `12px` / `16px` rhythm to maximize queue density without crowding.

## Elevation & Depth

5KD uses **pure flat tonal layering with 1px hairline borders**—there are zero drop shadows anywhere in the interface. Depth is conveyed strictly through surface value steps from `#000000` (canvas) to `#0D0E10` (surface) to `#15171A` (elevated), separated by `1px` `#1F2328` borders.

### Named Rules
**The Zero-Shadow Rule.** Never add drop shadows or blur effects. Separate overlapping or nested surfaces exclusively with `#0D0E10` / `#15171A` tonal steps and `1px` hairline borders.

## Shapes

Compact, mechanical geometry with consistent `7px` corner rounding (`Rounding::same(7.0)`) on buttons, cards, and the brand mark, paired with `4px` rounding (`Rounding::same(4.0)`) on slim `8px`-tall progress bar tracks.

## Components

Components feel crisp, tactile, and mechanical—compact `7px` corners, `1px` borders, and monospace telemetry readouts.

### Buttons
- **Shape:** Compact rounded rectangle (`7px` radius).
- **Primary:** Kick Green (`#00E701`) fill with Void Black (`#000000`) bold text.
- **Secondary:** Elevated Panel (`#15171A`) fill, `1px` Hairline Border (`#1F2328`), Crisp White (`#F4F6F8`) bold text (`12.5px`).
- **Hover / Focus:** Border shifts to Hover Border (`#2E343C`) or Kick Green Hover (`#061A08`) tint.

### Cards / Containers
- **Corner Style:** `7px` radius.
- **Background:** Console Surface (`#0D0E10`).
- **Shadow Strategy:** Flat, `1px` Hairline Border (`#1F2328`), zero shadows.
- **Internal Padding:** `12px`.

### Progress Bar
- **Track:** `8px` height, `4px` radius, Elevated Panel (`#15171A`) fill with `1px` `#1F2328` stroke.
- **Fill:** Kick Green (`#00E701`) (or semantic status color) with `4px` radius, paired with a right-aligned monospace percentage label.

## Do's and Don'ts

### Do:
- **Do** use `FontFamily::Monospace` for all live progress percentages, frame counts, and timestamps.
- **Do** preserve the `#000000` -> `#0D0E10` -> `#15171A` surface hierarchy with `1px` `#1F2328` borders.
- **Do** keep UI zoom scaling (`100%`–`150%`) functional across all custom-drawn widgets.

### Don't:
- **Don't** introduce drop shadows, gradients, or glassmorphism blurs.
- **Don't** use Kick Green (`#00E701`) for large container backgrounds or body text.
- **Don't** use proportional fonts for rapidly updating numeric telemetry.
