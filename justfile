set dotenv-load
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

# List the commands
default:
    @just --list

# Start Postgres and give this worktree its own database and port
setup:
    @cargo run --quiet --locked --package xtask -- setup

# Check formatting and lints
check:
    @cargo run --quiet --locked --package xtask -- check

# Run all tests
test:
    @cargo run --quiet --locked --package xtask -- test

# Run a product, on-call or catalog, or one of its commands
run product="on-call" *arguments="":
    @cargo run --quiet --locked --package xtask -- run {{product}} {{arguments}}
