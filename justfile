set dotenv-load
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

# List the commands
default:
    @just --list

# Start Postgres, give this worktree its own database and port, and install the web packages
setup:
    @cargo run --quiet --locked --package xtask -- setup

# Check formatting, lints and types
check:
    @cargo run --quiet --locked --package xtask -- check

# Build the screens and run all tests
test:
    @cargo run --quiet --locked --package xtask -- test

# Run a product, on-call, catalog, work, docs or hub, or suite for all of them, or a command
run product="on-call" *arguments="":
    @cargo run --quiet --locked --package xtask -- run {{product}} {{arguments}}
