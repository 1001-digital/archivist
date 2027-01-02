"""Retry a stable release only when GitHub could not allocate a hosted runner."""

import json
import os
import re
import subprocess
from pathlib import Path

ALLOCATION_ERROR = "The job was not acquired by Runner of type hosted even after multiple attempts"


def api(path, method="GET"):
    route = f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"
    body = subprocess.check_output(["gh", "api", "--method", method, route])
    return json.loads(body) if body else None


def retry(run, repo, request=api):
    if not (
        run["path"] == ".github/workflows/release.yml"
        and run["head_repository"]["full_name"] == repo
        and run["event"] == "push"
        and re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", run["head_branch"] or "")
        and run["conclusion"] == "failure"
        and 1 <= run["run_attempt"] <= 3
    ):
        return "Not an eligible release attempt"

    path = f"actions/runs/{run['id']}"
    attempt = run["run_attempt"]
    jobs = request(f"{path}/attempts/{attempt}/jobs?per_page=100")
    # rerun-failed-jobs retries every failed job. Refuse mixed or partial results.
    if len(jobs["jobs"]) != jobs["total_count"]:
        return "Incomplete job list"
    failed = [j for j in jobs["jobs"] if j["conclusion"] not in ("success", "skipped")]
    if not failed:
        return "No failed jobs"
    for job in failed:
        if (job["conclusion"] not in ("cancelled", "failure")
                or job["runner_id"] != 0 or job["runner_name"] or job["steps"]):
            return "A job ran or failed for another reason"
        annotations = request(f"check-runs/{job['id']}/annotations?per_page=100")
        errors = [a["message"] for a in annotations if a["annotation_level"] == "failure"]
        if errors != [ALLOCATION_ERROR]:
            return "Missing or ambiguous runner allocation error"

    # A maintainer may already have retried this run while the event was queued.
    current = request(path)
    if (current["run_attempt"] != attempt or current["status"] != "completed"
            or current["conclusion"] != "failure"):
        return "Release attempt is no longer current"
    request(f"{path}/rerun-failed-jobs", "POST")
    return f"Requested retry {attempt} of 3 for release run {run['id']}"


if __name__ == "__main__":
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    print(retry(event["workflow_run"], os.environ["GITHUB_REPOSITORY"]))
