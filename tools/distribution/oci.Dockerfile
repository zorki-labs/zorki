FROM gcr.io/distroless/cc-debian12@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f AS libgcc

FROM docker.io/library/busybox:1.37.0-glibc@sha256:555de78fa64c3a15fd442992286d06d568b3a7d704fb8c9bf628b435d529d2a2
ARG TARGETARCH

COPY --from=libgcc /lib/*-linux-gnu/libgcc_s.so.1 /lib/
COPY --from=libgcc /usr/share/doc/libgcc-s1/copyright /usr/local/share/doc/libgcc-s1/copyright
COPY --chmod=0755 ${TARGETARCH}/zorki /usr/local/bin/zorki
COPY ${TARGETARCH}/notices/ /usr/local/share/doc/zorki/

ENV HOME=/nonexistent
USER 65532:65532
WORKDIR /
ENTRYPOINT []
CMD ["zorki", "--help"]
