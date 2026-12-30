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

# Run Polder On-call, or one of its commands
run *arguments:
    @cargo run --quiet --locked --package polder-on-call -- {{arguments}}
