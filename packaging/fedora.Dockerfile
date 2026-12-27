# Builder for QVirt's rpm packages: the distribution's Rust, just, GTK 4 and PAM headers, rpmbuild
# and systemd's macros for it.
ARG BASE=fedora:latest
FROM ${BASE}
RUN dnf -y install rust cargo just gcc pkgconf-pkg-config gtk4-devel pam-devel rpm-build \
        systemd-rpm-macros binutils tar \
    && dnf clean all
