#!/usr/bin/env bash
set -euo pipefail
version=$1
shift 2
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+-test\.[0-9]+$ ]]
exec cargo +1.98.1 build --locked --release "$@"
