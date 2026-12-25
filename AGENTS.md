# Agent instructions

Disk Viewer shows how full each disk is and what is taking the storage. No app code exists yet.

## Before you write code

1. Read `docs/spec.md`.
2. Open `design/mock.html` in a browser and click through it. It is the visual reference.
3. Settle the target operating system and tech stack, listed under "Open decisions" in the spec. Ask the owner about the operating system; don't assume one. Record both answers in the spec.

## Rules

- Keep it barebones: one screen that answers "how full is each disk?" and "what is taking the storage?". History, growth comparisons, alerts, watched folders and a block map were in an earlier mock and were dropped on purpose. Don't add them back unless the owner asks.
- The app only reads disks. It must not delete, move or change the user's files.
- `design/mock.html` is a reference, not app code. Its disks, folders and sizes are invented; never ship them as real data.
- If the design changes, update the mock, `design/mock.png` and the spec together.

## When you add the app

Put the install, run, test and lint commands in this file and in `README.md`, and add the stack's build output to `.gitignore`.
