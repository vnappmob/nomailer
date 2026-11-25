#!/usr/bin/env bash
# UI end-to-end tests in WebKit, headless (decision D35; "Test automation"
# in docs/02-architecture.md). Opt-in: not part of scripts/ci.sh, because
# Playwright's WebKit is a separate download. Once per machine:
#
#   npx --prefix ui playwright install webkit
#
# Usage: scripts/e2e.sh [playwright test arguments]
# Starts the Vite dev server in the e2e mode (stub bridge) on port 5199 (`NOMAILER_E2E_PORT` changes it).
set -eu
cd "$(dirname "$0")/../ui"
exec npx playwright test "$@"
