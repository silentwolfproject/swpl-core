# SWPL Dockerfile
# Multi-stage build for minimal final image

# ============================================================
# Build stage
# ============================================================
# Builder tracks current stable 1.x (same policy as the @stable
# toolchains in CI). It must stay >= 1.85: Cargo.lock pins crates
# whose manifests require edition2024 (e.g. indexmap 2.14+), which
# Cargo 1.78 cannot parse ("feature `edition2024` is required").
FROM rust:1-slim-bookworm AS builder

# Install build dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    libclang-dev \
    libsqlite3-dev \
    cmake \
    && rm -rf /var/lib/apt/lists/*

# Create build directory
WORKDIR /build

# Copy source
COPY . .

# Build with optimizations
RUN cargo build --release --locked

# ============================================================
# Runtime stage
# ============================================================
FROM debian:bookworm-slim AS runtime

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libssl3 \
    libsqlite3-0 \
    && rm -rf /var/lib/apt/lists/*

# Create non-root user (and its home: without this, WORKDIR below would
# be created root-owned and `swpl build` in the container could not write
# into the working directory)
RUN useradd -r -s /bin/false -u 1000 swpl \
    && mkdir -p /home/swpl && chown swpl:swpl /home/swpl

# Copy binary and stdlib
COPY --from=builder /build/target/release/swpl /usr/local/bin/swpl
COPY --from=builder /build/stdlib /usr/local/share/swpl/stdlib

# Set permissions
RUN chmod +x /usr/local/bin/swpl && \
    chown -R swpl:swpl /usr/local/share/swpl/stdlib

# Switch to non-root user
USER swpl

# Set working directory
WORKDIR /home/swpl

# Default command
ENTRYPOINT ["swpl"]
CMD ["--help"]

# ============================================================
# Labels
# ============================================================
LABEL org.opencontainers.image.title="SWPL"
LABEL org.opencontainers.image.description="SWPL - A statically typed, compiled language with Python-like syntax"
LABEL org.opencontainers.image.authors="SWPL Team"
LABEL org.opencontainers.image.url="https://github.com/silentwolfproject/swpl-core"
LABEL org.opencontainers.image.source="https://github.com/silentwolfproject/swpl-core"
LABEL org.opencontainers.image.vendor="SWPL Project"
LABEL org.opencontainers.image.licenses="MIT OR Apache-2.0"
