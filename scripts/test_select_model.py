import unittest
from unittest.mock import call, patch

import select_model as models


class Routes(unittest.TestCase):
    env = {"PAPER_TRADER_API_KEY": "test-key", "PAPER_TRADER_API_MODEL": models.PRIMARY}

    @patch("select_model.check")
    def test_diagnostic_stops_at_first_working_model(self, check):
        check.side_effect = [0, 0, 404, 0, 0, 200]
        self.assertEqual(models.select(self.env, diagnostic=True), models.PRIMARY)
        self.assertEqual(check.call_args_list, [call(m, "test-key") for m in models.RANKED[:6]])

    @patch("select_model.check")
    def test_regular_run_prefers_working_route(self, check):
        check.return_value = 200
        self.assertEqual(models.select(self.env), models.PRIMARY)
        check.assert_called_once_with(models.PRIMARY, "test-key")

    @patch("select_model.check")
    def test_retired_route_switches_and_schema_rejection_retries_json(self, check):
        check.side_effect = [404, 422, 200]
        self.assertEqual(models.select(self.env), models.RANKED[0])
        self.assertEqual(check.call_args_list[-1], call(models.RANKED[0], "test-key", strict=False))

    @patch("select_model.check")
    def test_stop_on_authentication_or_quota_failures(self, check):
        for status in (401, 403, 429):
            check.reset_mock()
            check.return_value = status
            with self.assertRaises(SystemExit):
                models.select(self.env, diagnostic=True)
            check.assert_called_once()

    @patch("select_model.check")
    def test_skip_probes_for_custom_routes_and_absent_keys(self, check):
        models.select({})
        models.select(dict(self.env, PAPER_TRADER_API_URL="https://example.org"))
        self.assertEqual(models.select(dict(self.env, PAPER_TRADER_API_MODEL="custom")), "custom")
        check.assert_not_called()
