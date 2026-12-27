# Builder for QVirt's rpm packages: the distribution's Rust, just, GTK 4 headers and rpmbuild.
ARG BASE=fedora:latest
FROM ${BASE}
RUN dnf -y install rust cargo just gcc pkgconf-pkg-config gtk4-devel rpm-build binutils tar \
    && dnf clean all
