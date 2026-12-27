# Builder for QVirt's deb packages: the distribution's Rust, just, GTK 4 and PAM headers and dpkg-dev
# (dpkg-shlibdeps works out the library dependencies).
ARG BASE=ubuntu:26.04
FROM ${BASE}
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
       rustc cargo just gcc libc6-dev pkg-config libgtk-4-dev libpam0g-dev dpkg-dev binutils xz-utils \
       ca-certificates \
    && rm -rf /var/lib/apt/lists/*
