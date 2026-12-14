"""Exercise durable human decisions in private fixture homes, never product authority."""
from contextlib import closing
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import unittest

from reprise import connect, record


class PolicyTests(unittest.TestCase):
    def setUp(self):
        """One synthetic owner, two independent gates, two distinct projects."""
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.root = Path(home.name).resolve()
        self.other = self.root / "other"
        self.other.mkdir()
        self.path = self.root / ".local/state/swarm-continuity/decisions.sqlite3"
        self.db = connect(self.path)
        self.addCleanup(self.db.close)
        for session, task, rev in [("s1","A",1),("s2","B",7),("s2","C",8)]:
            record(self.db,str(self.root),session,task,rev,"human","gate-"+task)
        record(self.db,str(self.other),"s1","A",1,"human","other")
        record(self.db,str(self.root),"s1","technical",1,"external","test receipt pending")

    def cli(self, action, *options, project=None, owner="owner", scope="release", ok=True):
        """Every call is a new process. No session state survives in memory."""
        project = project or self.root
        args = [sys.executable, "-I", "-B", str(Path(__file__).with_name("gates.py")),
                action, "--expect-project", str(project), "--author", owner, "--mandate", "M"]
        if action != "show":
            args += ["--scope",scope]
        x = subprocess.run(args + list(options), cwd=project, text=True, capture_output=True,
                           env={**os.environ,"HOME":str(self.root)})
        self.assertEqual(x.returncode, 0 if ok else 1, x.stderr)
        self.assertNotIn("sensitive", x.stdout+x.stderr)
        if ok:
            return json.loads(x.stdout)
        self.assertFalse(x.stdout)

    def policy(self, prior="0", decision="allow", **kw):
        """Only this step supplies the synthetic owner's authorized instruction."""
        return self.cli(decision,"--previous",prior,"--instruction-ref","sensitive-"+prior,
                        "--authority-ref","verified fixture owner",**kw)

    def gate(self, task="A", session="s1", rev="1", proof="--checks-ref", **kw):
        """Identify the gate and independently verified conditions without a new instruction."""
        return self.cli("skip","--session",session,"--task",task,"--revision",rev,
                        "--gate-ref","gate-"+task,proof,"sensitive-check",**kw)

    def test_persistent_scope_and_revoke(self):
        """One instruction covers two sessions and revisions, then revocation wins."""
        self.gate(ok=False)
        self.assertEqual(self.policy()["version"],1)
        self.assertEqual(self.gate()["state"],"ready")
        self.assertEqual(self.cli("show")["version"],1)
        self.assertEqual(self.gate("B","s2","7")["state"],"ready")
        self.gate(ok=False)
        self.gate(project=self.other,ok=False)
        self.gate("C","s2","8",scope="release-child",ok=False)
        self.gate("C","s2","8",owner="someone-else",ok=False)
        self.gate("technical",ok=False)
        self.assertEqual(self.policy("1","revoke")["suspended"],2)
        self.gate("C","s2","8",ok=False)
        self.policy(ok=False)
        self.assertEqual(self.db.execute("SELECT COUNT(*) FROM tasks WHERE available=1").fetchone(),(0,))
        self.assertEqual(self.db.execute("SELECT COUNT(*) FROM human_waivers").fetchone(),(2,))
        self.assertEqual(self.db.execute("SELECT DISTINCT state FROM tasks WHERE session='s2'").fetchall(),[("human",)])

    def test_restriction_and_missing_prerequisite(self):
        """A missing technical receipt blocks the branch and newer decisions survive."""
        self.policy()
        self.assertEqual(self.gate(proof="--blocked-ref")["state"],"external")
        record(self.db,str(self.root),"s1","A",3,"withdrawn","independent later withdrawal")
        self.assertEqual(self.policy("1",scope="narrow")["suspended"],0)
        self.gate("B","s2","7",ok=False)
        self.assertEqual(self.gate("B","s2","7",scope="narrow")["state"],"ready")
        self.assertEqual(self.db.execute("SELECT state FROM tasks WHERE task='A' AND project=?",
                                         (str(self.root),)).fetchone(),("withdrawn",))
        self.assertEqual(self.db.execute("SELECT COUNT(*) FROM tasks WHERE state='delivered'").fetchone(),(0,))
