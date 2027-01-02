# GitLab merge request pilot

Use the [job fragment](gitlab-ci.yml) in a downstream project with Agent
Skills. Each run inspects an explicit list of packages in the current checkout
and prints a counts-only summary. Coverage describes that selection.
Comparison with the target branch and merge policy are outside the pilot.

## Runner administrator

Use an isolated Linux runner tagged `zorki-isolated`. Run the job as an
unprivileged identity with its disposable checkout and the trusted bundle.
Keep the bundle and its parent directories outside the checkout and read-only
to the job identity. Limit the runner's credentials and filesystem mounts.
Apply the deployment's network restrictions to the analysis step. GitLab and
the Runner still need connectivity to schedule the job and provide the checkout.

Build the CLI archive from a trusted checkout pinned to a reviewed commit,
or obtain a verified archive built from that commit. Record the full revision
(`git rev-parse HEAD`) with the installed bundle and verify it against the
approved revision. The installer copies the adapter, shared validator and
schema from that checkout. Check the printed CLI version against the
checkout's package version and use a new bundle directory for updates.

Preparation uses Rust 1.91 or later, Python 3.13 (tested with 3.13.13) and
uv (tested with 0.11.19). The [runtime dependency pins](../../integrations/ci/requirements.txt)
cover all five Python distributions. On a connected staging machine,
prefetch Cargo dependencies and use
`python3.13 -m pip download --only-binary=:all: -r integrations/ci/requirements.txt --dest /srv/approved/zorki-wheels`
to prepare a verified internal wheelhouse for the runner's platform.

```sh
archive=$(python3 tools/distribution/archive.py build | sed -n 1p)
package=$(basename "$archive" .tar.gz)
unpack=$(mktemp -d) &&
  python3 tools/distribution/archive.py verify "$archive" \
    --extract-to "$unpack/release" &&
  sh integrations/ci/install.sh /opt/zorki "$unpack/release/$package/zorki" \
    /srv/approved/zorki-wheels &&
  /opt/zorki/bin/zorki --version
```

The build prints the archive path first. For an archive you obtained, set
`archive` to its path and keep the `.sha256` file next to it.

Run installation as the bundle owner on the runner or during a trusted base
image build, then expose the bundle read-only to jobs. Keep its virtual
environment at the installation path with access to its trusted Python
interpreter. uv runs during provisioning only. If the wheels are already
in uv's cache, the installer also accepts two arguments and uses it offline.
The installer requires `THIRD-PARTY-LICENSES` and
`RUST-STANDARD-LIBRARY-COPYRIGHT.html` next to the executable, including
for custom builds. Use the notices produced with that executable. Keep both
files at the bundle root alongside Zorki's Apache-2.0 `LICENSE` when copying
the bundle or building an image.

## Project owner

Copy the fragment directly into the project's root `.gitlab-ci.yml`. Keep
`test` among its stages or choose an existing stage. Match the runner tag to
the isolated runner configured for the project. If the project has
`workflow:rules`, allow `merge_request_event` alongside its existing
workflows. GitLab requires a matching MR rule in the root configuration.
[GitLab MR configuration](https://docs.gitlab.com/ci/pipelines/merge_request_pipelines/#configure-merge-request-pipelines)

Replace the sample path with a Skill directory containing its own root
`SKILL.md`. Add one `--skill` per additional package. The job checks the
whole selection on every MR. Quote each path that contains spaces.
Use `--skill .` for a `SKILL.md` at the checkout root. An installed JSON
selection can also use `"."` for the root.

```yaml
script:
  - /opt/zorki/bin/zorki-ci --skill .agents/skills/report-format --skill '.agents/skills/second example'
```

GitLab can show the script command and its arguments in the job log. To
keep paths out of the command, ask the runner administrator to place a
JSON array of paths under `/opt/zorki/selections/report-skills.json`. Use a
public selection name and call `/opt/zorki/bin/zorki-ci --selection report-skills`.
Keep debug tracing disabled. `inherit:variables: false` disables inheritance
of YAML defaults. Configure the runner and project separately so the job
receives no secrets or privileged credentials.
[GitLab inheritance settings](https://docs.gitlab.com/ci/yaml/#inheritvariables)

Treat MR-editable YAML as project configuration. For fork MRs, prefer the
fork pipeline with its own restricted runner and bundle. A parent-project
pipeline can use the fork's YAML with the parent's resources and variables.
Only run reviewed configuration with the intended privileges.
[GitLab fork pipelines](https://docs.gitlab.com/ci/pipelines/merge_request_pipelines/#use-with-forked-projects)

## Read the result

```text
ZORKI | Skill inspection
  Selected packages        2
  Complete                 1
  Limited                  0
  Partial                  1
  Failed                   0
  Security findings        1
  Capability observations  2
  Ambiguous candidates     0
  Coverage gaps            1
  Result                   Partial
```

The adapter counts SKL findings and CAP observations independently. CAP
counts categories per package. `Ambiguous candidates` counts categories whose
only code match goes through a name that may have been reassigned. These are
not included in the observations. A capability describes static evidence, with
execution and data transfer unknown. A failed package contributes no counts
and leaves available results from other packages visible.

| Adapter exit | Result |
| ---: | --- |
| 0 | All selected reports are complete or limited. `Limited` means that a package contains possible code that was not analyzed, under `scripts/` or elsewhere in the package. Findings are visible in the summary and the job succeeds. An explicitly empty installed selection prints `No packages selected`. |
| 42 | At least one validated partial result and zero technical failures. GitLab allows this single exit code and displays the warning. |
| 1 | Technical failure, including missing packages, subprocess errors, exhausted time or invalid reports. The job fails even when some reports were usable. |
| 2 | Invalid invocation, including missing selection arguments or an invalid path. |

[GitLab exit-code behavior](https://docs.gitlab.com/ci/yaml/#allow_failureexit_codes)

Select up to 32 distinct packages. The adapter limits each package to 10
seconds and the inspection loop to 120 seconds. It gives each CLI process an
explicit environment, reads the original JSON and diagnostics separately
with byte limits, and validates the [v1 contract](../../schemas/README.md)
before counting. The 24 MiB limit for JSON covers the largest report the
CLI can produce within its entry and path limits. The job writes aggregate numbers and fixed diagnostics to
the GitLab log. Reports stay in memory and the job creates no cache or artifacts.

## Reproduce locally

With a native archive and the development dependencies cached, run this from
the checkout. Set `archive` as in the installation commands above. Add
`--wheelhouse DIR` to use local runtime wheels.

```sh
uv run --offline --python 3.13 --script examples/gitlab-ci/check.py \
  --archive "$archive"
```

The check verifies the archive, provisions a temporary bundle with its
license notices, runs the job command against synthetic packages and
verifies complete, limited, partial and failed outcomes. It
tests paths, environment isolation, raw-stream rejection, timeouts and job
cancellation during CLI startup and inspection.
For initial setup, cache PyYAML 6.0.3 and the pinned runtime dependencies
using an approved development index or local wheels.

Local YAML and process checks exercise the example without GitLab. To validate
on your instance, paste the complete downstream configuration into CI Lint,
then open a synthetic merge request on the isolated runner. Check job
selection, success for complete evidence, the code-42 warning and a failed
job for a missing manifest.
[GitLab CI Lint](https://docs.gitlab.com/ci/yaml/lint/)
