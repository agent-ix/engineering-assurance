// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const source = dirname(fileURLToPath(import.meta.url));
const target = resolve(source, "../schemas");
const roots = {
  Release: "release-frontmatter.schema.json",
  ControlPeriodRequest: "control-period-request-v1.schema.json",
  SampleSelection: "control-period-selection-v1.schema.json",
  ControlPeriodReport: "control-period-report-v1.schema.json",
  AccessReviewVerificationProjection: "access-review-verification-projection-v1.schema.json",
};

function verifyLocalReferences(schema, filename) {
  const pending = [schema];
  while (pending.length > 0) {
    const node = pending.pop();
    if (node === null || typeof node !== "object") continue;
    if ("$id" in node && node !== schema) {
      throw new Error(`${filename} carries a nested schema resource`);
    }
    if ("$ref" in node) {
      const local = /^#\/\$defs\/([^/]+)$/.exec(node.$ref);
      if (!local || !Object.hasOwn(schema.$defs ?? {}, local[1])) {
        throw new Error(`${filename} contains an unresolved or nonlocal reference: ${node.$ref}`);
      }
    }
    pending.push(...Object.values(node));
  }
}

const scratch = mkdtempSync(join(tmpdir(), "engineering-assurance-schemas-"));
try {
  // The module is a package input. Keep the toolchain's node_modules outside it.
  const build = join(scratch, "build");
  mkdirSync(build);
  for (const file of ["main.tsp", "tspconfig.yaml", "package.json", "pnpm-lock.yaml"]) {
    copyFileSync(join(source, file), join(build, file));
  }
  execFileSync("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts", "--prefer-offline"], {
    cwd: build,
    stdio: "inherit",
  });
  execFileSync(
    process.execPath,
    [
      join(build, "node_modules/@typespec/compiler/entrypoints/cli.js"),
      "compile",
      join(build, "main.tsp"),
      "--output-dir",
      join(scratch, "generated"),
    ],
    { cwd: build, stdio: "inherit" },
  );
  const outputs = Object.entries(roots).map(([model, filename]) => {
    const schema = JSON.parse(
      readFileSync(join(scratch, "generated", "@typespec/json-schema", `${model}.json`), "utf8"),
    );
    if (!schema.$id?.endsWith(`/${filename}`)) {
      throw new Error(`${model} did not emit the expected schema ID`);
    }
    verifyLocalReferences(schema, filename);
    return [join(target, filename), `${JSON.stringify(schema, null, 2)}\n`];
  });
  if (process.argv.includes("--check")) {
    for (const [path, expected] of outputs) {
      if (readFileSync(path, "utf8") !== expected) {
        throw new Error(`${path} is out of date. Run pnpm generate.`);
      }
    }
  } else {
    for (const [path, contents] of outputs) writeFileSync(path, contents);
  }
} finally {
  rmSync(scratch, { force: true, recursive: true });
}
