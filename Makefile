# ghostmd: build and install under ~/.local (no sudo). Override PREFIX to install elsewhere.
PREFIX  ?= $(HOME)/.local
DESTDIR ?=
CARGO   ?= cargo
BINARY  ?= target/release/ghostmd

BINDIR  = $(DESTDIR)$(PREFIX)/bin
APPDIR  = $(DESTDIR)$(PREFIX)/share/applications
ICONDIR = $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps

.PHONY: build install uninstall set-default unset-default test

build:
	$(CARGO) build --release

test:
	$(CARGO) test

# The desktop entry gets the absolute path of the installed binary because the
# GNOME session may not have ~/.local/bin on its PATH.
install: build
	install -Dm755 "$(BINARY)" "$(BINDIR)/ghostmd"
	install -d "$(APPDIR)"
	exec='$(PREFIX)/bin/ghostmd'; case "$$exec" in *" "*) exec="\"$$exec\"";; esac; \
	  sed "s|^Exec=.*|Exec=$$exec %F|" dev.ghostmd.app.desktop > "$(APPDIR)/dev.ghostmd.app.desktop"
	chmod 644 "$(APPDIR)/dev.ghostmd.app.desktop"
	install -Dm644 assets/ghostmd.svg "$(ICONDIR)/ghostmd.svg"
	-update-desktop-database "$(APPDIR)"
	-gtk-update-icon-cache -f -t "$(DESTDIR)$(PREFIX)/share/icons/hicolor"
	@echo "installed to $(DESTDIR)$(PREFIX); run 'make set-default' to open Markdown files with ghostmd"

uninstall:
	rm -f "$(BINDIR)/ghostmd" "$(APPDIR)/dev.ghostmd.app.desktop" "$(ICONDIR)/ghostmd.svg"
	-update-desktop-database "$(APPDIR)"
	-gtk-update-icon-cache -f -t "$(DESTDIR)$(PREFIX)/share/icons/hicolor"

# Default application for Markdown, user level only. Previous values are recorded.
set-default:
	sh scripts/mime-default.sh set

unset-default:
	sh scripts/mime-default.sh unset
