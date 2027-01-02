"""Offline checks for the privileged release retry workflow."""

import unittest
from unittest.mock import Mock, call

from retry_runner import ALLOCATION_ERROR, retry


class RetryTest(unittest.TestCase):
    def setUp(self):
        self.repo = "1001-digital/archivist"
        self.run = dict(id=42, path=".github/workflows/release.yml", event="push",
                        head_repository={"full_name": self.repo}, head_branch="v0.1.7",
                        run_attempt=3, status="completed", conclusion="failure")
        self.job = dict(id=10, conclusion="cancelled", runner_id=0, runner_name="", steps=[])
        self.jobs = dict(total_count=3, jobs=[dict(conclusion="success"), self.job,
                                              dict(conclusion="skipped")])
        self.annotations = [dict(annotation_level="failure", message=ALLOCATION_ERROR),
                            dict(annotation_level="notice", message="Capacity constraints")]
        self.path = "actions/runs/42"

    def test_retry_uses_the_same_run_and_only_failed_jobs(self):
        api = Mock(side_effect=[self.jobs, self.annotations, self.run, None])
        retry(self.run, self.repo, api)
        self.assertEqual(api.call_args_list, [
            call(self.path + "/attempts/3/jobs?per_page=100"),
            call("check-runs/10/annotations?per_page=100"),
            call(self.path),
            call(self.path + "/rerun-failed-jobs", "POST"),
        ])

    def test_ignore_unrelated_events_and_stop_after_three_retries(self):
        api = Mock()
        for change in [dict(run_attempt=4), dict(event="workflow_dispatch"),
                       dict(head_branch="main"), dict(head_branch="v1.0.0-beta"),
                       dict(head_repository={"full_name": "other/repo"}),
                       dict(path=".github/workflows/checks.yml"),
                       dict(conclusion="cancelled"), dict(conclusion="success")]:
            retry({**self.run, **change}, self.repo, api)
        api.assert_not_called()

    def test_never_retry_partial_results_started_jobs_or_mixed_failures(self):
        for change in [dict(runner_id=123), dict(runner_name="runner"),
                       dict(steps=[{"name": "Sign"}]), dict(conclusion="timed_out")]:
            self.jobs["jobs"][0] = {**self.job, **change}
            retry(self.run, self.repo, Mock(side_effect=[self.jobs]))
        self.jobs["jobs"][0] = dict(conclusion="success")
        self.jobs["total_count"] += 1
        retry(self.run, self.repo, Mock(side_effect=[self.jobs]))

    def test_check_every_failed_job_before_retrying(self):
        self.jobs["jobs"][2] = {**self.job, "id": 11}
        api = Mock(side_effect=[self.jobs, self.annotations, []])
        retry(self.run, self.repo, api)
        self.assertEqual(api.call_args_list[-1], call("check-runs/11/annotations?per_page=100"))

    def test_require_unambiguous_allocation_failure_and_current_attempt(self):
        other = dict(annotation_level="failure", message="Signing failed")
        for annotations in [[], [other], self.annotations + [other], self.annotations[1:]]:
            retry(self.run, self.repo, Mock(side_effect=[self.jobs, annotations]))
        for change in [dict(run_attempt=4), dict(status="in_progress"), dict(conclusion="success")]:
            retry(self.run, self.repo, Mock(side_effect=[
                self.jobs, self.annotations, {**self.run, **change}]))


if __name__ == "__main__":
    unittest.main()
