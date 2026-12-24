# syntax=docker/dockerfile:1
# Follows docs/first-signed-release.md on a fresh repository, then verifies the
# release on a second computer that never held the signing key. From the root:
#
#   docker build --pull --no-cache --progress=plain -f tests/guide_run/Dockerfile .
#
# The images and the tools are the newest ones on the day of the run.

# What the guide asks a reader to have before the install commands.
FROM rust:trixie AS computer
COPY --from=node:lts-trixie /usr/local/bin/node /usr/local/bin/node
COPY --from=node:lts-trixie /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && apt-get update \
 && apt-get install -y --no-install-recommends git openssh-client jq ca-certificates curl gcc libc6-dev \
 && useradd --create-home --shell /bin/bash owner \
 && install -d -o owner /guide /handover
COPY README.md Cargo.toml /guide/
COPY docs/first-signed-release.md /guide/docs/
COPY tests/guide_run/walk.rs /guide/
RUN rustc --edition 2024 -D warnings --test -o /tmp/walk-test /guide/walk.rs && /tmp/walk-test \
 && rustc --edition 2024 -D warnings -O -o /usr/local/bin/walk /guide/walk.rs
USER owner
ENV HOME=/home/owner USER=owner CARGO_HOME=/home/owner/.cargo CARGO_BUILD_JOBS=4 \
    NPM_CONFIG_PREFIX=/home/owner/.npm-global \
    PATH=/home/owner/.cargo/bin:/home/owner/.npm-global/bin:/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
WORKDIR /home/owner

# The first computer: the repository, the signing key and the release.
FROM computer AS release
# Step 3 of the guide also uses cargo-nextest.
RUN mkdir -p "$CARGO_HOME/bin" \
 && curl -LsSf https://get.nexte.st/latest/linux | tar zxf - -C "$CARGO_HOME/bin"
RUN walk release /guide /handover

# The second computer: it receives the bare repository and the signer line only.
FROM computer AS verify
COPY --from=release /handover /handover
RUN walk verify /guide /handover
