SHELL := /bin/sh

TOOLCHAIN_BIN := $(HOME)/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin

ifeq ($(wildcard $(TOOLCHAIN_BIN)/cargo),)
CARGO := cargo
RUSTC_ENV :=
else
CARGO := $(TOOLCHAIN_BIN)/cargo
RUSTC_ENV := RUSTC=$(TOOLCHAIN_BIN)/rustc
endif

ARGS ?= --repo .

.PHONY: help run run-release build build-release test lint fmt fmt-check check clean

help: ## Show available commands
	@awk 'BEGIN {FS = ":.*## "; printf "\nAvailable targets:\n"} /^[a-zA-Z0-9_-]+:.*## / {printf "  %-14s %s\n", $$1, $$2}' $(MAKEFILE_LIST)

run: ## Run reviewer in debug mode (override ARGS='...')
	$(RUSTC_ENV) $(CARGO) run -- $(ARGS)

run-release: ## Run reviewer in release mode (override ARGS='...')
	$(RUSTC_ENV) $(CARGO) run --release -- $(ARGS)

build: ## Build debug binary
	$(RUSTC_ENV) $(CARGO) build

build-release: ## Build release binary
	$(RUSTC_ENV) $(CARGO) build --release

test: ## Run tests
	$(RUSTC_ENV) $(CARGO) test

lint: ## Run clippy with warnings denied
	$(RUSTC_ENV) $(CARGO) clippy --all-targets --all-features -- -D warnings

fmt: ## Format code
	$(CARGO) fmt

fmt-check: ## Check formatting
	$(CARGO) fmt --check

check: fmt-check lint test ## Run all local checks

clean: ## Clean build artifacts
	$(RUSTC_ENV) $(CARGO) clean
