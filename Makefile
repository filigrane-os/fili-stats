# Sismographe (fili-stats): build, test and install.
#
#   make                build the release binary
#   make test           unit tests, translations, bar menu, ctl catalog
#   make check          formatting, clippy (pedantic, warnings are errors), then make test
#   make dev run        quick build without link-time optimisation, then the window with the QML read from the sources
#   sudo make install   install under /usr/local (PREFIX=/usr for a system package)
#   make install-data   everything but the programs (launcher, icon, licences, what the shell reads)
PREFIX ?= /usr/local
DESTDIR ?=
BINDIR ?= $(PREFIX)/bin
DATADIR ?= $(PREFIX)/share
SVDIR ?= /etc/sv
CARGO ?= cargo
TARGET_DIR ?= $(if $(CARGO_TARGET_DIR),$(CARGO_TARGET_DIR),target)
# cxx-qt finds Qt through qmake (Qt 6 only)
QMAKE ?= $(firstword $(wildcard /usr/lib/qt6/bin/qmake6 /usr/lib64/qt6/bin/qmake6 /usr/lib/qt6/bin/qmake /usr/lib64/qt6/bin/qmake) $(shell command -v qmake6 qmake-qt6 2>/dev/null))
export QMAKE

.PHONY: all build dev run test check install install-data uninstall

all: build

build:
	$(CARGO) build --workspace --release --locked

test: build
	$(CARGO) test --workspace --release --locked
	python3 -I scripts/check-i18n.py
	python3 -I scripts/check-shell-menu.py
	python3 -I scripts/fili-api-lint --app .

check:
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --release --locked --all-targets -- -D warnings
	$(MAKE) test

install: build install-data
	install -Dm755 $(TARGET_DIR)/release/fili-stats $(DESTDIR)$(BINDIR)/fili-stats
	ln -sf fili-stats $(DESTDIR)$(BINDIR)/sismographe
	install -Dm755 $(TARGET_DIR)/release/fili-stats-window $(DESTDIR)$(BINDIR)/fili-stats-window
	install -Dm755 data/sv/run $(DESTDIR)$(SVDIR)/fili-stats/run
	install -Dm755 data/sv/finish $(DESTDIR)$(SVDIR)/fili-stats/finish
	ln -sfn /run/runit/supervise.fili-stats $(DESTDIR)$(SVDIR)/fili-stats/supervise

install-data:
	install -Dm644 data/fili-stats.desktop $(DESTDIR)$(DATADIR)/applications/fili-stats.desktop
	install -Dm644 icons/fili-stats.svg $(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/fili-stats.svg
	install -Dm644 LICENSE $(DESTDIR)$(DATADIR)/licenses/fili-stats/LICENSE
	for f in licenses/*; do install -Dm644 $$f $(DESTDIR)$(DATADIR)/licenses/fili-stats/$$(basename $$f); done
	mkdir -p $(DESTDIR)$(DATADIR)/filigrane/shell
	cp -r shell/. $(DESTDIR)$(DATADIR)/filigrane/shell/

uninstall:
	rm -f $(DESTDIR)$(SVDIR)/fili-stats/run $(DESTDIR)$(SVDIR)/fili-stats/finish $(DESTDIR)$(SVDIR)/fili-stats/supervise
	-rmdir $(DESTDIR)$(SVDIR)/fili-stats
	rm -f $(DESTDIR)$(BINDIR)/fili-stats $(DESTDIR)$(BINDIR)/fili-stats-window $(DESTDIR)$(BINDIR)/sismographe
	rm -f $(DESTDIR)$(DATADIR)/applications/fili-stats.desktop $(DESTDIR)$(DATADIR)/icons/hicolor/scalable/apps/fili-stats.svg
	rm -f $(DESTDIR)$(DATADIR)/filigrane/shell/ctl/fili-stats.json $(DESTDIR)$(DATADIR)/filigrane/shell/appmenu/fili-stats.json $(DESTDIR)$(DATADIR)/filigrane/shell/lia/fili-stats.md $(DESTDIR)$(DATADIR)/filigrane/shell/firewall/fili-stats.toml $(DESTDIR)$(DATADIR)/filigrane/shell/firewall/fili-stats-window.toml
	for f in module.toml StatsModule.qml StatsPanel.qml i18n/fr.json; do rm -f $(DESTDIR)$(DATADIR)/filigrane/shell/fili-bar/stats/$$f; done
	-rmdir $(DESTDIR)$(DATADIR)/filigrane/shell/fili-bar/stats/i18n $(DESTDIR)$(DATADIR)/filigrane/shell/fili-bar/stats
	for f in LICENSE licenses/*; do rm -f $(DESTDIR)$(DATADIR)/licenses/fili-stats/$$(basename $$f); done
	-rmdir $(DESTDIR)$(DATADIR)/licenses/fili-stats

# Development: after a change of a .qml file just run again, no build (the kit stays the one pinned in Cargo.toml)
dev:
	$(CARGO) build --workspace --profile fast

run:
	@test -x $(TARGET_DIR)/fast/fili-stats-window || { echo "build first (make dev)" >&2; exit 1; }
	FILI_QML_DIR=$(CURDIR)/qml QT_QUICK_BACKEND=software $(TARGET_DIR)/fast/fili-stats-window $(ARGS)
