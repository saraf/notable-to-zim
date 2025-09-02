# Makefile for Notable-to-Zim project
# Supports running pytest tests, coverage, linting, virtual environment setup, script execution, and Rust version
# Compatible with MSYS2 and Python 3.12.11

# Smart Python detection - tries multiple common paths
PYTHON := $(shell command -v python3 2>/dev/null || command -v /mingw64/bin/python3 2>/dev/null || command -v /usr/bin/python3 2>/dev/null || echo "python3-not-found")

# Rust detection
CARGO := $(shell command -v cargo 2>/dev/null || echo "cargo-not-found")
RUSTC := $(shell command -v rustc 2>/dev/null || echo "rustc-not-found")

# Use venv Python when available, fallback to system Python
VENV_PYTHON = $(shell [ -f venv/bin/python3 ] && echo "venv/bin/python3" || echo "$(PYTHON)")
PYTEST = pytest
PIP = pip3
NOTABLE_NOTES_DIR = /g/My Drive/MarkdownNotes/notes/
ZIM_NOTEBOOK_DIR = /d/aalhad/TestNotable
LOG_FILE = test.log

# Build directories
RUST_TARGET_DIR = target
RUST_BINARY = $(RUST_TARGET_DIR)/release/import_notable
RUST_DEBUG_BINARY = $(RUST_TARGET_DIR)/debug/import_notable

.PHONY: all test coverage clean zim-clean zim-run zim-run-dry zim-run-rust zim-run-rust-dry lint setup venv check-pandoc check-python check-rust format format-check rust-build rust-test rust-clean rust-setup

all: test lint

# Check Python installation before doing anything
check-python:
	@if [ "$(PYTHON)" = "python3-not-found" ]; then \
		echo "[ERROR] Python 3 not found. Please install Python 3 or ensure it's in PATH."; \
		echo "For MSYS2, try: pacman -S mingw-w64-x86_64-python"; \
		echo "Common Python locations:"; \
		echo "  - /mingw64/bin/python3"; \
		echo "  - /usr/bin/python3"; \
		echo "  - python3 (if in PATH)"; \
		exit 1; \
	fi
	@echo "Using Python: $(PYTHON)"
	@$(PYTHON) --version

# Check Rust installation
check-rust:
	@if [ "$(CARGO)" = "cargo-not-found" ]; then \
		echo "[ERROR] Cargo not found. Please install Rust from https://rustup.rs/"; \
		echo "For MSYS2, try: pacman -S mingw-w64-x86_64-rust"; \
		exit 1; \
	fi
	@if [ "$(RUSTC)" = "rustc-not-found" ]; then \
		echo "[ERROR] Rustc not found. Please install Rust from https://rustup.rs/"; \
		exit 1; \
	fi
	@echo "Using Cargo: $(CARGO)"
	@echo "Using Rustc: $(RUSTC)"
	@$(CARGO) --version
	@$(RUSTC) --version

# Run all unit tests with verbose output (Python)
test:
	@$(VENV_PYTHON) -m $(PYTEST) tests/ --verbose

# Run tests with coverage report (Python)
coverage:
	@$(VENV_PYTHON) -m $(PYTEST) tests/ --verbose --cov=import_notable --cov-report=term-missing

# Clean up cache directories, virtual environment, logs, and Rust build artifacts
clean:
	@rm -rf __pycache__ tests/__pycache__ .pytest_cache venv *.log
	@if [ -d "$(RUST_TARGET_DIR)" ]; then rm -rf $(RUST_TARGET_DIR); fi
	@echo "Cleaned up cache directories, virtual environment, logs, and Rust build artifacts"

# Clean up Zim notebook for testing
zim-clean:
	@rm -rf $(ZIM_NOTEBOOK_DIR)/Journal/*
	@rm -rf $(ZIM_NOTEBOOK_DIR)/raw_ai_notes
	@rm -f $(ZIM_NOTEBOOK_DIR)/raw_ai_notes.txt
	@echo "Cleaned up Zim notebook Journal and raw_ai_notes"

# Run Python version with debug logging
zim-run:
	@time $(VENV_PYTHON) import_notable.py --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-file $(LOG_FILE) --log-level DEBUG

# Run Python version in dry-run mode
zim-run-dry:
	@$(VENV_PYTHON) import_notable.py --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-file $(LOG_FILE) --log-level DEBUG --dry-run

# Run Rust version with debug logging
zim-run-rust: rust-build
	@time $(RUST_BINARY) --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-file $(LOG_FILE) --log-level DEBUG

# Run Rust version in dry-run mode
zim-run-rust-dry: rust-build
	@$(RUST_BINARY) --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-file $(LOG_FILE) --log-level DEBUG --dry-run

# Format code with Black (Python)
format:
	@$(VENV_PYTHON) -m black import_notable.py tests/
	@echo "Code formatted with Black"

# Check formatting without modifying files (Python)
format-check:
	@$(VENV_PYTHON) -m black --check import_notable.py tests/

# Enhanced linting target (Python)
lint: format-check
	@$(VENV_PYTHON) -m flake8 import_notable.py tests/

# Create virtual environment
venv: check-python
	@$(PYTHON) -m venv venv || { echo "[ERROR] Failed to create virtual environment. Ensure 'python3 -m venv' is available."; exit 1; }
	@echo "Virtual environment created at 'venv'. Activate it with:"
	@echo "  MSYS2/Linux: source venv/bin/activate"
	@echo "  Windows: source venv/Scripts/activate"

# Install Python dependencies in virtual environment
setup: venv
	@venv/bin/python3 -m pip --version >/dev/null 2>&1 || { echo "[ERROR] pip not found in virtual environment. Try re-running 'make venv'."; exit 1; }
	@if [ -f "requirements-dev.txt" ]; then \
		echo "Installing development dependencies from requirements-dev.txt"; \
		venv/bin/python3 -m pip install -r requirements-dev.txt; \
	elif [ -f "requirements.txt" ]; then \
		echo "Installing dependencies from requirements.txt"; \
		venv/bin/python3 -m pip install -r requirements.txt; \
		echo "Installing additional development tools"; \
		venv/bin/python3 -m pip install pytest pytest-cov flake8 black; \
	else \
		echo "[WARNING] No requirements.txt or requirements-dev.txt found"; \
		echo "Installing basic development tools"; \
		venv/bin/python3 -m pip install pytest pytest-cov flake8 black pyyaml python-dateutil; \
	fi
	@echo "Dependencies installed in virtual environment successfully"
	@echo "Activate the virtual environment with:"
	@echo "  MSYS2/Linux: source venv/bin/activate"

# Setup Rust project (create directory structure)
rust-setup: check-rust
	@if [ ! -d "src" ]; then mkdir -p src; fi
	@echo "Rust project structure created"
	@echo "Make sure to copy the Rust code into src/ directory"

# Build Rust version (release)
rust-build: check-rust rust-setup
	@$(CARGO) build --release
	@echo "Rust version built successfully at $(RUST_BINARY)"

# Build Rust version (debug)
rust-build-debug: check-rust rust-setup
	@$(CARGO) build
	@echo "Rust debug version built successfully at $(RUST_DEBUG_BINARY)"

# Run Rust tests
rust-test: check-rust
	@$(CARGO) test

# Clean Rust build artifacts
rust-clean:
	@if [ -d "$(RUST_TARGET_DIR)" ]; then $(CARGO) clean; fi
	@echo "Rust build artifacts cleaned"

# Format Rust code
rust-format: check-rust
	@$(CARGO) fmt
	@echo "Rust code formatted"

# Check Rust code formatting
rust-format-check: check-rust
	@$(CARGO) fmt -- --check

# Lint Rust code
rust-lint: check-rust rust-format-check
	@$(CARGO) clippy -- -D warnings

# Check if Pandoc is installed
check-pandoc:
	@command -v pandoc >/dev/null 2>&1 || { echo "[ERROR] Pandoc is not installed. Install it from https://pandoc.org/"; exit 1; }
	@echo "Pandoc is installed"

# Performance comparison target
performance-compare: rust-build
	@echo "Running performance comparison between Python and Rust versions..."
	@echo "=== Python Version ==="
	@time $(VENV_PYTHON) import_notable.py --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-level ERROR --dry-run > /dev/null
	@echo ""
	@echo "=== Rust Version ==="
	@time $(RUST_BINARY) --notable-dir "$(NOTABLE_NOTES_DIR)" --zim-dir "$(ZIM_NOTEBOOK_DIR)" --log-level ERROR --dry-run > /dev/null
