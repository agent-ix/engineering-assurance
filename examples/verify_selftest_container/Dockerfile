# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 Agent-IX

# The machine `selftest --run` is rehearsed on: the program, its runner files
# and the two programs that the listed tests need. The build context is the
# staging folder that `verify_selftest_container` writes. The base has the same
# or a newer C library than the machine that built the programs.
FROM ubuntu:26.04
RUN apt-get update \
    && apt-get install --yes --no-install-recommends git openssh-client
COPY engineering-assurance /usr/local/bin/engineering-assurance
COPY cache /opt/kit/cache
ENV EA_SELFTEST_CACHE_DIR=/opt/kit/cache
USER ubuntu
WORKDIR /tmp
