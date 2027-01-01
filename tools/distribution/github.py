"""Read GitHub release evidence through the GitHub CLI."""

import json
import re
import subprocess
from urllib.request import HTTPRedirectHandler, Request, build_opener


REPOSITORY = "zorki-labs/zorki"
MAIN_REF = "refs/heads/main"
FULL_SHA = re.compile(r"[0-9a-f]{40}")


def require_main_scope(repository, ref, commit):
    if repository != REPOSITORY or ref != MAIN_REF or not FULL_SHA.fullmatch(commit):
        raise ValueError("Expected the zorki-labs/zorki main ref and a full commit SHA.")


def get_json(endpoint, *, paginate=False, run=subprocess.check_output):
    options = ["--paginate", "--slurp"] if paginate else []
    return json.loads(run(["gh", "api", "--method", "GET", *options, endpoint]))


def paged_records(pages, key=None):
    if not isinstance(pages, list) or not pages:
        raise ValueError("GitHub returned no response pages.")
    if key is None:
        if not all(isinstance(page, list) for page in pages):
            raise ValueError("GitHub returned an invalid list of records.")
        return [record for page in pages for record in page]
    if not all(isinstance(page, dict) and isinstance(page.get(key), list) for page in pages):
        raise ValueError("GitHub returned an invalid list of records.")
    records = [record for page in pages for record in page[key]]
    if any(page.get("total_count") != len(records) for page in pages):
        raise ValueError("GitHub returned incomplete or inconsistent evidence.")
    return records


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def release_writer(token):
    if not token:
        raise ValueError("GitHub release writes require a token.")
    opener = build_opener(NoRedirect())

    def post(url, data, content_type):
        request = Request(url, method="POST", data=data, headers={
            "Authorization": f"Bearer {token}",
            "Accept": "application/vnd.github+json",
            "X-GitHub-Api-Version": "2026-03-10",
            "Content-Type": content_type,
        })
        # A failed request may already have reached GitHub. Never retry a write.
        with opener.open(request, timeout=60) as response:
            limit = 2 * 1024 * 1024
            body = response.read(limit + 1)
            if response.status != 201 or len(body) > limit:
                raise ValueError("Unexpected response from a GitHub release write.")
            return json.loads(body)

    return post
