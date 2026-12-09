# VoxRust UI

This directory is the visual foundation for the desktop control surface.

The interface intentionally avoids common AI-generated UI patterns: no hero gradients, glassmorphism, oversized cards, decorative blobs, excessive rounded containers, or competing accent colors.

## Design direction

- Strong typographic hierarchy and predictable spacing.
- Quiet surfaces with subtle borders instead of shadows and effects.
- Compact navigation inspired by professional productivity software.
- One primary action per view.
- Neutral UI with a restrained accent color.
- Information density without visual clutter.
- Local-first messaging that is clear rather than promotional.

The direction is informed by the hierarchy, spacing, restrained navigation, and reduced visual noise described in Linear's recent UI work, Stripe's emphasis on visual hierarchy and spacing, and Notion's standardized spacing rhythm. It is an original VoxRust interface, not a copy of any of those products.

The UI talks to the Rust engine through Tauri commands (`list_devices`, `list_models`, `pick_model`, `start_engine`, `stop_engine`, `engine_status`). Opened in a plain browser it shows a notice instead, since there is no backend to call.
