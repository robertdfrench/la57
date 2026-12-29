"""Exercise the socket installer's trust checks without touching the host."""
import hashlib
import io
from importlib.machinery import SourceFileLoader
from importlib.util import module_from_spec, spec_from_loader
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock
import zipfile


class Deployment(unittest.TestCase):
    def setUp(self):
        script = Path(__file__).resolve().parents[1] / "deploy" / "repaso-install"
        loader = SourceFileLoader("installer", str(script))
        app = self.app = module_from_spec(spec_from_loader("installer", loader))
        loader.exec_module(app)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        app.RELEASES = Path(temp.name)
        app.CURRENT = app.RELEASES / "current"
        app.report = Mock()
        app.wait_for = Mock(return_value=True)
        self.sha = "a" * 40
        self.workflow = {
            "head_sha": self.sha, "event": "push", "path": ".github/workflows/deploy.yml",
            "head_branch": "trunk", "repository": {"id": app.REPO_ID},
            "head_repository": {"id": app.REPO_ID},
        }
        self.responses = {
            "actions/runs/9": self.workflow,
            "git/ref/heads/trunk": {"object": {"sha": self.sha}},
        }
        app.github = self.responses.__getitem__
        self.bundle()

    def bundle(self, extra=None):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as archive:
            for name in ["base", "web/index.html", "web/repaso.html", "web/fonts/font"]:
                archive.writestr(name, name)
            if extra:
                archive.writestr(extra, "unexpected")
        self.data = buf.getvalue()
        self.responses["actions/artifacts/7"] = {
            "expired": False, "workflow_run": {"id": 9}, "name": f"repaso-{self.sha}-1",
            "digest": "sha256:" + hashlib.sha256(self.data).hexdigest(),
        }

    def install(self):
        with unittest.mock.patch("sys.stdin", buffer=io.BytesIO(b"7\n" + self.data)):
            self.app.deploy()

    def test_installs_binary_and_assets(self):
        self.install()
        self.assertEqual(self.app.CURRENT.resolve().name, self.sha)
        self.assertEqual((self.app.CURRENT / "base").stat().st_mode & 0o777, 0o755)
        self.assertTrue((self.app.CURRENT / "web/fonts/font").is_file())
        self.app.wait_for.assert_called_once_with(self.sha)

    def test_rejects_untrusted_runs(self):
        for key, value in [("head_branch", "other"), ("event", "pull_request"),
                           ("path", ".github/workflows/test.yml"), ("head_repository", {"id": 5})]:
            with self.subTest(key=key), unittest.mock.patch.dict(self.workflow, {key: value}):
                with self.assertRaises(ValueError):
                    self.install()
        self.assertFalse(self.app.CURRENT.is_symlink())

    def test_rejects_altered_download(self):
        self.data += b"extra"
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.install()

    def test_rejects_paths_outside_the_release(self):
        self.bundle("web/../../other")
        with self.assertRaisesRegex(ValueError, "path"):
            self.install()
        self.assertEqual(list(self.app.RELEASES.iterdir()), [])

    def test_rejects_superseded_build(self):
        self.responses["git/ref/heads/trunk"]["object"]["sha"] = "b" * 40
        with self.assertRaisesRegex(SystemExit, "obsolete"):
            self.install()
        self.assertEqual(list(self.app.RELEASES.iterdir()), [])

    def test_rolls_back_failed_start(self):
        previous = "b" * 40
        (self.app.RELEASES / previous).mkdir()
        self.app.CURRENT.symlink_to(previous)
        self.app.wait_for.side_effect = [False, True]
        with self.assertRaisesRegex(SystemExit, "Health check failed"):
            self.install()
        self.assertEqual(self.app.CURRENT.resolve().name, previous)
        self.app.wait_for.assert_called_with(previous)
