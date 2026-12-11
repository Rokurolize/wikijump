#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
chmod +x "${ROOT}/scripts/hooks/pre-commit"
git -C "${ROOT}" config core.hooksPath scripts/hooks
echo "Configured core.hooksPath=scripts/hooks"
