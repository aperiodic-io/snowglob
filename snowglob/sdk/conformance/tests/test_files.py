import os

from .base import Case, dial, head

MIB = 1 << 20


class Files(Case):
    def test_reply(self):
        s = self.session()
        j = self.ok(s.put("a.txt", b"hello"))
        self.assertEqual((j["path"], j["bytes"], j["vms_summoned"]), ("/work/a.txt", 5, 0))
        r = s.get("a.txt")
        self.assertEqual((r.status, r.raw, r.headers.get_content_type()), (200, b"hello", "application/octet-stream"))

    def test_any_bytes(self):
        s = self.session()
        for data in [bytes(range(256)) * 10, b"", b"\0", b"\r\n\r\n0\r\n\r\n", "é🦀".encode(), os.urandom(300_001)]:
            with self.subTest(len(data)):
                self.assertEqual(self.ok(s.put("f", data))["bytes"], len(data))
                self.assertEqual(s.get("f").raw, data)

    def test_commands_see_the_same_files(self):
        s = self.session()
        s.put("in", b"a\0b\xff")
        self.assertEqual(s.out("cat in | od -An -tx1 | tr -d ' \\n'"), "610062ff")
        s.exec(r"mkdir -p d; printf 'x\000\377' > d/out")
        self.assertEqual(s.get("d/out").raw, b"x\0\xff")

    def test_size_limit(self):
        s = self.session()
        data = os.urandom(MIB)
        self.ok(s.put("max", data))
        self.assertEqual(s.get("max").raw, data)
        self.refused(s.put("more", data + b"x"), 413)
        self.refused(s.get("more"), 404)
        s.exec(f"head -c {MIB + 1} /dev/zero > big")
        self.refused(s.get("big"), 413)

    def test_overwriting_replaces_everything(self):
        s = self.session()
        s.put("f", b"long content")
        s.put("f", b"short")
        self.assertEqual(s.get("f").raw, b"short")

    def test_directories_are_made(self):
        s = self.session()
        self.ok(s.put("a/b/c/f", b"deep"))
        self.assertEqual(s.out("cat a/b/c/f"), "deep")

    def test_names(self):
        s = self.session()
        for n in ["with space", "a+b", "100%", "%41", "ünï 🦀", "q?x=1&path=z", "a#b", "'\"$x`", "-rf", "new\nline"]:
            with self.subTest(n):
                self.ok(s.put(n, n.encode()))
                self.assertEqual(s.get(n).raw, n.encode())
        self.assertEqual(s.out("ls | wc -l").strip(), "11")  # the newline counts twice

    def test_paths_are_relative_to_work_whatever_the_directory(self):
        s = self.session()
        s.exec("cd /tmp")
        s.put("f", b"1")
        for p in ["/work/f", "./f", "x/../f", "a//../f"]:
            with self.subTest(p):
                self.assertEqual(s.get(p).raw, b"1")

    def test_paths_outside_are_refused(self):
        s = self.session()
        for p in ["", "..", "../etc/passwd", "a/../../etc/passwd", "/etc/passwd", "/work/../etc/passwd", "/workshop/f", "/", "/work",
                  "/work/", ".", "d/", "nul\0l"]:
            with self.subTest(p):
                self.refused(s.get(p), 400)
                self.refused(s.put(p, b"x"), 400)
        self.refused(self.call("GET", f"{s.path}/files"), 400)
        self.refused(self.call("GET", f"{s.path}/files?path=%ff"), 400)

    def test_missing_files_and_wrong_kinds(self):
        s = self.session()
        s.exec("mkdir d; echo x > f")
        self.refused(s.get("nope"), 404)
        self.refused(s.get("nope/deeper"), 404)
        self.refused(s.get("f/child"), 404)
        self.refused(s.get("d"), 400)
        self.refused(s.put("d", b"x"), 400, 409)
        self.refused(s.put("f/child", b"x"), 400, 409)
        self.assertEqual(s.out("cat f"), "x\n")

    def test_files_are_available_while_a_command_runs(self):
        s = self.session()
        s.put("f", b"1")
        l = s.later("sleep 2")
        self.assertEqual(s.get("f").raw, b"1")
        self.ok(l.get())

    def test_chunked_upload(self):
        s = self.session()
        with dial() as c:
            c.sendall(head("PUT", s.file("f"), "Transfer-Encoding: chunked") + b"5\r\nhello\r\n1;ext=1\r\n\0\r\n0\r\n\r\n")
            self.assertIn(b" 200 ", c.recv(4096).split(b"\r\n")[0])
        self.assertEqual(s.get("f").raw, b"hello\0")

    def test_undo_reverts_a_write(self):
        s = self.session()
        s.put("f", b"1")
        s.put("f", b"2")
        self.assertTrue(self.ok(s.post("undo"))["undo"]["reverted"])
        self.assertEqual(s.get("f").raw, b"1")
