.PHONY: pot update check install
pot update check install:
	@set -e; for d in settings installer portal screencapture; do $(MAKE) -C "$$d" $@; done
