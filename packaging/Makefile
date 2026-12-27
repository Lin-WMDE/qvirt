# Builds QVirt's core (qvirtd, qvirt, qvirt-mcp, qvirt-usb) and its GTK window as packages for
# Fedora (.rpm) and for Ubuntu (.deb). Each build runs in a container of that distribution, from a
# clean `git archive` of a commit, with the distribution's own Rust. The WMDE window is not built:
# it needs WMDE's local libcosmic. QEMU, the UEFI firmware, swtpm, virtiofsd and the rest come from
# the distribution's repositories as the packages' dependencies.
#
# The deb is built on the oldest Ubuntu it is for, the LTS: what is linked there also runs on the
# newer ones. `make check-deb` installs the same file on each of them.
#
#   make              rpm and deb
#   make rpm          Fedora only;  make deb - Ubuntu only
#   make check        install the built packages into fresh containers and start QEMU with
#                     the parts QVirt needs
#   make version      print the version the packages get
#   make clean        remove the packages and source archives (the cargo caches stay)
#
# Variables: REF (what to build, default HEAD), FEDORA and UBUNTU (base images), UBUNTUS (the
# images the deb is checked on), OUT (where packages go), CACHE (cargo registry and target dirs),
# NOCHECK=1 (skip the core's tests), PULL=1 (refresh the base images first), CPUS (the processor
# threads the containers may take, as `docker run --cpuset-cpus` has them; all without it).

HERE    := $(patsubst %/,%,$(dir $(abspath $(lastword $(MAKEFILE_LIST)))))
ROOT    := $(abspath $(HERE)/..)

REF     ?= HEAD
FEDORA  ?= fedora:45
UBUNTU  ?= ubuntu:26.04
UBUNTUS ?= $(UBUNTU) ubuntu:26.10
OUT     ?= $(ROOT)/target/packages
CACHE   ?= $(ROOT)/target/packaging
CPUS    ?=
NOCHECK ?=
PULL    ?=

COMMIT  := $(shell git -C $(ROOT) rev-parse --short=7 $(REF))
# <version from Cargo.toml>.<commits since the tag pre-*>.g<commit>, as the Arch package has it
BASEVER := $(shell git -C $(ROOT) show $(REF):Cargo.toml | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)
COUNT   := $(shell git -C $(ROOT) describe --long --tags --match 'pre-*' --abbrev=7 $(REF) | sed -E 's/.*-([0-9]+)-g[0-9a-f]+$$/\1/')
VERSION := $(BASEVER).$(COUNT).g$(COMMIT)
SRC     := $(OUT)/src/qvirt-$(COMMIT).tar

ifeq ($(strip $(COMMIT)),)
$(error $(REF) is not a commit of $(ROOT))
endif
ifeq ($(strip $(COUNT)),)
$(error there is no tag pre-* before $(REF): git fetch --tags, a shallow clone has none)
endif

LIMIT      := $(if $(strip $(CPUS)),--cpuset-cpus $(CPUS))
DOCKER_RUN = docker run --rm $(LIMIT) --user $$(id -u):$$(id -g) -e HOME=/tmp \
	-v $(HERE):/pkg:ro -v $(OUT):/out \
	-e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target \
	-e VERSION=$(VERSION) -e NOCHECK=$(NOCHECK)

.PHONY: all rpm deb image-fedora image-ubuntu check check-rpm check-deb clean version

all: rpm deb

version:
	@echo $(VERSION)

$(SRC):
	mkdir -p $(OUT)/src
	git -C $(ROOT) archive --format=tar --prefix=qvirt/ -o $@ $(REF)

image-fedora:
	docker build -q $(if $(PULL),--pull) --build-arg BASE=$(FEDORA) \
		-t qvirt-pkg-fedora -f $(HERE)/fedora.Dockerfile $(HERE)

image-ubuntu:
	docker build -q $(if $(PULL),--pull) --build-arg BASE=$(UBUNTU) \
		-t qvirt-pkg-ubuntu -f $(HERE)/ubuntu.Dockerfile $(HERE)

rpm: $(SRC) image-fedora
	mkdir -p $(OUT)/fedora $(CACHE)/fedora/cargo $(CACHE)/fedora/target
	rm -f $(OUT)/fedora/*.rpm
	$(DOCKER_RUN) -v $(CACHE)/fedora/cargo:/cargo -v $(CACHE)/fedora/target:/target \
		qvirt-pkg-fedora /pkg/build.sh rpm /out/src/qvirt-$(COMMIT).tar /out/fedora

# A target directory for each base: build scripts linked on a newer Ubuntu do not run on an older one.
deb: UTARGET = $(CACHE)/ubuntu/target-$(subst :,-,$(notdir $(UBUNTU)))
deb: $(SRC) image-ubuntu
	mkdir -p $(OUT)/ubuntu $(CACHE)/ubuntu/cargo $(UTARGET)
	rm -f $(OUT)/ubuntu/*.deb
	$(DOCKER_RUN) -v $(CACHE)/ubuntu/cargo:/cargo -v $(UTARGET):/target \
		qvirt-pkg-ubuntu /pkg/build.sh deb /out/src/qvirt-$(COMMIT).tar /out/ubuntu

check: check-rpm check-deb

# A fresh base image, not the builder: the packages must bring everything they need.
check-rpm:
	docker run --rm $(LIMIT) -v $(HERE):/pkg:ro -v $(OUT)/fedora:/pkgs:ro $(FEDORA) sh /pkg/check.sh rpm

check-deb:
	set -e; for base in $(UBUNTUS); do echo "== $$base"; \
		docker run --rm $(LIMIT) -v $(HERE):/pkg:ro -v $(OUT)/ubuntu:/pkgs:ro $$base sh /pkg/check.sh deb; done

clean:
	rm -rf $(OUT)/fedora $(OUT)/ubuntu $(OUT)/src
