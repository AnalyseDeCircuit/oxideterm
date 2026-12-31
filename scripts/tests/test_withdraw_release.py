"""Exercise withdrawal and interrupted recovery without contacting either host."""

import json
import sys
import unittest
from copy import deepcopy
from pathlib import Path
from unittest.mock import patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[2] / ".github/scripts"), *sys.path]):
    import withdraw_release as release


BAD = "v2.6.1"
GOOD = "v2.6.0"


def manifest(tag):
    return json.dumps({
        "version": tag[1:],
        "platforms": {"linux-x86_64": {"url": f"{release.GITHUB}/download/{tag}/app.AppImage"}},
    }).encode()


class WithdrawalTests(unittest.TestCase):
    def setUp(self):
        self.gh = {
            tag: dict(id=index, tag_name=tag, name=tag, body="original", draft=False,
                      prerelease=False, assets=[])
            for index, tag in enumerate((GOOD, BAD, release.BETA))
        }
        self.atom = deepcopy(self.gh)
        for tag, state in ((GOOD, "none"), (BAD, "latest"), (release.BETA, "pre")):
            self.atom[tag]["release_status"] = state
        for host in (self.gh, self.atom):
            host[release.BETA]["assets"] = [{"id": 42, "name": "latest.json"}]
        self.latest = {release.GITHUB: BAD, release.ATOM: BAD}
        self.beta = {release.GITHUB: manifest("v2.7.0-beta.1"), release.ATOM: manifest(BAD)}
        self.writes = []
        self.enterContext(patch.object(release, "report"))
        self.enterContext(patch.object(release, "github", self.github))
        self.enterContext(patch.object(release, "public", self.public))
        self.verify = self.enterContext(patch.object(release, "verify_recovery", return_value=manifest(GOOD)))
        self.enterContext(patch.object(release.mirror, "atomgit_http", self.atomgit))
        self.upload = self.enterContext(patch.object(release.mirror, "upload_asset_to_atomgit",
                                                     side_effect=self.upload_beta))
        self.enterContext(patch.object(release.time, "sleep"))
        self.cli = self.enterContext(patch.object(release.subprocess, "run",
                                                  side_effect=AssertionError("unexpected CLI")))

    def github(self, route, patch=None):
        if route.startswith("actions/"):
            return {"workflow_runs": []}
        if route == "releases/latest":
            return self.gh[self.latest[release.GITHUB]]
        if patch is None:
            return deepcopy(self.gh[route.split("/")[-1]])
        tag = (GOOD, BAD)[int(route.split("/")[-1])]
        self.writes.append(("github", tag))
        if patch["make_latest"] == "true":
            self.latest[release.GITHUB] = tag
        self.gh[tag].update(patch)

    def atomgit(self, token, url, method="GET", payload=None):
        tag = url.split("/")[-1]
        if method == "GET":
            if tag == "latest":
                tag = self.latest[release.ATOM]
            return 200, deepcopy(self.atom[tag])
        self.writes.append(("atomgit", tag))
        if method == "DELETE":
            self.assertEqual(url, f"{release.ATOM_API}/releases/updater-beta/attach_files/42")
            self.atom[release.BETA]["assets"].clear()
            del self.beta[release.ATOM]
            return 204, {}
        self.assertEqual(method, "PATCH")
        self.atom[tag].update(payload)
        self.latest[release.ATOM] = tag
        return 200, {}

    def upload_beta(self, token, api, tag, name, path, log):
        self.assertEqual((tag, name), ("updater-beta", "latest.json"))
        self.atom[tag]["assets"].append({"name": name})
        self.beta[release.ATOM] = Path(path).read_bytes()
        self.writes.append(("upload", tag))

    def public(self, url):
        if url == release.ATOM_API + "/releases/latest":
            return json.dumps(self.atom[self.latest[release.ATOM]]).encode()
        if url == release.GITHUB + "/latest/download/latest.json":
            return manifest(self.latest[release.GITHUB])
        if url == release.ATOM + "/download/v2.6.0/latest.json":
            return manifest(GOOD)
        for base in self.latest:
            if url == base + "/download/updater-beta/latest.json":
                if base not in self.beta:
                    raise RuntimeError("public Beta URL missing")
                return self.beta[base]
        self.fail(url)

    def test_preview_and_failed_preflight_never_publish(self):
        release.withdraw(BAD, GOOD, "startup failure", "token", True)
        for tag in (BAD, "v2.7.0", "v2.6.0-beta.2", "v2.6.0/other"):
            with self.assertRaises(RuntimeError):
                release.withdraw(BAD, tag, "startup failure", "token", False)
        self.verify.side_effect = RuntimeError("invalid signature")
        with self.assertRaisesRegex(RuntimeError, "invalid signature"):
            release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.assertEqual(self.writes, [])

    def test_new_latest_during_package_checks_is_not_overwritten(self):
        def publish(*args):
            self.atom["v2.6.2"] = {"tag_name": "v2.6.2", "release_status": "latest"}
            self.latest[release.ATOM] = "v2.6.2"
            return manifest(GOOD)

        self.verify.side_effect = publish
        with self.assertRaisesRegex(RuntimeError, "Unexpected Latest"):
            release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.assertEqual(self.writes, [])

    def test_github_replaces_only_the_affected_beta_manifest(self):
        self.beta[release.GITHUB] = manifest(BAD)
        self.beta[release.ATOM] = manifest("v2.7.0-beta.1")

        def beta_cli(args, check):
            self.assertTrue(check)
            if args[1] == "api":
                self.assertEqual(args[2:], ["-X", "DELETE", "repos/AnalyseDeCircuit/oxideterm/releases/assets/42"])
                del self.beta[release.GITHUB]
            else:
                self.assertNotIn(release.GITHUB, self.beta)
                self.assertEqual(args[:4], ["gh", "release", "upload", "updater-beta"])
                self.assertEqual(args[4].name, "latest.json")
                self.beta[release.GITHUB] = args[4].read_bytes()

        self.cli.side_effect = beta_cli
        release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.assertEqual(self.beta, {release.GITHUB: manifest(GOOD), release.ATOM: manifest("v2.7.0-beta.1")})

    def test_mirror_replay_cannot_resurrect_withdrawn_release(self):
        metadata = {"tagName": BAD, "name": "[WITHDRAWN] v2.6.1", "isDraft": False}
        with patch.object(release.subprocess, "check_output", return_value=json.dumps(metadata)):
            with self.assertRaisesRegex(SystemExit, "Refusing to mirror withdrawn"):
                release.mirror.github_release(release.REPO, BAD)

    def test_interrupted_beta_upload_resumes_without_replacing_newer_beta(self):
        self.upload.side_effect = RuntimeError("upload failed")
        with self.assertRaisesRegex(RuntimeError, "still need recovery"):
            release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.upload.assert_called_once()
        self.assertEqual(self.latest, {release.GITHUB: GOOD, release.ATOM: GOOD})
        self.assertTrue(self.gh[BAD]["prerelease"])
        self.assertEqual(self.atom[BAD]["release_status"], "pre")
        for releases in (self.gh, self.atom):
            self.assertEqual(releases[BAD]["name"], "[WITHDRAWN] v2.6.1")
            self.assertIn("startup failure\n\n---\n\noriginal", releases[BAD]["body"])
        self.assertNotIn(release.ATOM, self.beta)

        self.writes.clear()
        self.upload.side_effect = self.upload_beta
        release.withdraw(BAD, GOOD, "startup failure", "token", False)
        release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.assertEqual(self.writes, [("upload", "updater-beta")])
        self.assertEqual(self.beta, {release.GITHUB: manifest("v2.7.0-beta.1"), release.ATOM: manifest(GOOD)})

    def test_queued_competing_workflow_blocks_withdrawal(self):
        original = self.github

        def github_with_queued(route, patch=None):
            if route.startswith("actions/runs?status=queued"):
                return {"workflow_runs": [{"path": ".github/workflows/sync-atomgit.yml"}]}
            return original(route, patch)

        with patch.object(release, "github", github_with_queued):
            with self.assertRaisesRegex(RuntimeError, "competing writer"):
                release.withdraw(BAD, GOOD, "startup failure", "token", False)
        self.assertEqual(self.writes, [])

    def test_manifest_packages_accepts_core_only_older_release_and_rejects_unknown_keys(self):
        import base64

        version = "2.6.0"
        tag = f"v{version}"
        prefix = f"{release.GITHUB}/download/{tag}/OxideTerm_{version}_"
        core_keys = {}
        for arch, cpu in (("aarch64", "arm64"), ("x86_64", "x64")):
            core_keys.update({
                f"darwin-{arch}": f"macos_{cpu}.app.tar.gz",
                f"darwin-{arch}-app": f"macos_{cpu}.app.tar.gz",
                f"macos-{arch}": f"macos_{cpu}.app.tar.gz",
                f"{arch}-apple-darwin": f"macos_{cpu}.app.tar.gz",
                f"darwin-{arch}-portable": f"macos_{cpu}_portable.tar.gz",
                f"macos-{arch}-portable": f"macos_{cpu}_portable.tar.gz",
                f"{arch}-apple-darwin-portable": f"macos_{cpu}_portable.tar.gz",
                f"linux-{arch}-appimage": f"linux_{cpu}.AppImage",
                f"linux-{arch}": f"linux_{cpu}.AppImage",
                f"{arch}-unknown-linux-gnu": f"linux_{cpu}.AppImage",
                f"linux-{arch}-deb": f"linux_{cpu}.deb",
                f"linux-{arch}-rpm": f"linux_{cpu}.rpm",
                f"linux-{arch}-portable": f"linux_{cpu}_portable.tar.gz",
                f"windows-{arch}": f"windows_{cpu}-setup.exe",
                f"windows-{arch}-nsis": f"windows_{cpu}-setup.exe",
                f"{arch}-pc-windows-msvc": f"windows_{cpu}-setup.exe",
                f"{arch}-pc-windows-msvc-nsis": f"windows_{cpu}-setup.exe",
                f"windows-{arch}-portable": f"windows_{cpu}_portable.zip",
            })

        def make_sig(name):
            raw = f"untrusted comment: sig\nRWTdummy\ntrusted comment: OxideTerm {version} {name}\ndummysig"
            return base64.b64encode(raw.encode()).decode()

        platforms = {
            key: {"url": prefix + suffix, "signature": make_sig(f"OxideTerm_{version}_{suffix}")}
            for key, suffix in core_keys.items()
        }
        packages = release.manifest_packages(tag, {"version": version, "platforms": platforms})
        self.assertEqual(len(packages), 16)

        tampered = deepcopy(platforms)
        tampered["unknown-arch"] = {
            "url": prefix + "unknown.bin",
            "signature": make_sig(f"OxideTerm_{version}_unknown.bin"),
        }
        with self.assertRaisesRegex(RuntimeError, "unsupported or incomplete platform roster"):
            release.manifest_packages(tag, {"version": version, "platforms": tampered})
