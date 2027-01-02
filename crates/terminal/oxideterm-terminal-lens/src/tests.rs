use super::*;
use LensTone::*;

fn invocation(line: &str) -> CommandInvocation<'_> {
    CommandInvocation {
        line,
        typed: line,
        cwd: Some("/repo"),
    }
}

fn document(command: &str, output: &str) -> LensDocument {
    let mut lens = LensRegistry::default().open(&invocation(command)).unwrap();
    for line in output.lines() {
        lens.push_line(&OutputLine::plain(line));
    }
    lens.finish(Some(0));
    lens.render().unwrap()
}

fn raw_grid(command: &str, output: &str) {
    let mut lens = LensRegistry::default().open(&invocation(command)).unwrap();
    for line in output.lines() {
        lens.push_line(&OutputLine::plain(line));
    }
    lens.finish(Some(0));
    assert_eq!(lens.render(), None, "{command}");
}

fn table(doc: &LensDocument) -> &LensTable {
    let LensNode::Table(table) = &doc.body else {
        panic!("expected a table")
    };
    table
}

fn sections(doc: &LensDocument) -> &[StatusSection] {
    let LensNode::StatusList(sections) = &doc.body else {
        panic!("expected a status list")
    };
    sections
}

fn kv_sections(doc: &LensDocument) -> &[KeyValueSection] {
    let LensNode::KeyValue(sections) = &doc.body else {
        panic!("expected key-value sections")
    };
    sections
}

fn kv_entries(doc: &LensDocument) -> &[KeyValueEntry] {
    &kv_sections(doc)[0].entries
}

fn labels(table: &LensTable) -> Vec<&str> {
    table.columns.iter().map(|c| c.label.as_str()).collect()
}

fn cell(value: &str) -> LensCell {
    LensCell::Text(value.into())
}

fn link(display: &str, resolved: &str) -> LensCell {
    LensCell::Path {
        display: display.into(),
        target: Some(PathTarget {
            path: resolved.into(),
            line: None,
            col: None,
        }),
    }
}

fn target(path: &str, line: Option<u32>, col: Option<u32>) -> Option<PathTarget> {
    Some(PathTarget {
        path: path.into(),
        line,
        col,
    })
}

fn check_badge(cell: &LensCell, label: &str, tone: LensTone) {
    assert_eq!(
        cell,
        &LensCell::Badge {
            label: label.into(),
            tone,
        }
    );
}

#[test]
fn shell_words_and_global_options_preserve_argument_boundaries() {
    let command = ParsedCommand::parse(
        r#"env FOO='a b' command nohup time sudo -u root /usr/bin/kubectl -n prod get pods --context="dev | lab" a\ b ''"#,
    )
    .unwrap();
    assert_eq!(command.program(), "kubectl");
    assert_eq!(
        command.args(),
        [
            "-n",
            "prod",
            "get",
            "pods",
            "--context=dev | lab",
            "a b",
            ""
        ]
    );
    assert_eq!(
        command.subcommand_pair(&["-n"]),
        (Some("get"), Some("pods"))
    );
    assert_eq!(command.flag_value(&["--context"]), Some("dev | lab"));
    let git = ParsedCommand::parse("FOO=1 /usr/bin/git -C /repo status").unwrap();
    assert_eq!(git.subcommand(&["-C"]), Some("status"));
    assert_eq!(git.flag_value(&["-C"]), Some("/repo"));
    for suffix in [
        " | head",
        " >file",
        " <file",
        " 2>&1",
        " >>log",
        " && df",
        " || df",
        "; df",
        " &",
        " $(date)",
        " \"$(date)\"",
        " `date`",
        " 'open",
        " \\",
        "\ndf",
    ] {
        assert!(
            ParsedCommand::parse(&format!("git status{suffix}")).is_none(),
            "{suffix}"
        );
    }
}

#[test]
fn registry_ids_are_unique_and_help_routes_exclusively_to_docs() {
    let mut registry = LensRegistry::new();
    let mut seen = HashSet::new();
    for family in registry.families() {
        for lens in family.lenses {
            assert!(seen.insert(lens.id), "duplicate lens id: {}", lens.id);
        }
    }
    for command in ["kubectl top pods --help", "ss --help", "aws --help"] {
        assert_eq!(
            registry.open(&invocation(command)).unwrap().id(),
            "docs.help",
            "{command}"
        );
    }
    registry.set_disabled("docs.help", true);
    assert!(
        registry
            .open(&invocation("kubectl top pods --help"))
            .is_none()
    );
}

#[test]
fn registry_declines_mutations_streams_repls_and_machine_formats() {
    let registry = LensRegistry::new();
    for command in [
        // Mutating commands must never be intercepted as read-only listings.
        "git branch new",
        "git branch -D foo",
        "git tag -d v1",
        "git tag v1",
        "find . -delete",
        "find . -exec rm {} +",
        "crontab -r",
        "tar -xvf a.tar",
        "sysctl -w net.ipv4.ip_forward=1",
        "sysctl vm.swappiness=10",
        "ip route del default",
        "ufw allow 22",
        "iptables -A INPUT -j DROP",
        "nft flush ruleset",
        "mount /dev/sda /mnt",
        "openssl x509 -CA ca.pem",
        "npm audit fix",
        // Interactive REPLs and live streams must stay in the raw terminal.
        "docker stats",
        "docker logs -f api",
        "kubectl get pods -w",
        "journalctl -f",
        "nvidia-smi -l 1",
        "tail -f app.log",
        "mtr 1.1.1.1",
        "psql -d prod",
        "sqlite3 db",
        "fc",
        // Machine-readable / custom formats and non-listing wrappers.
        "docker ps -aq",
        "docker compose ps --format=json",
        "kubectl get pods -o yaml",
        "gh pr list --json title",
        "rg --json foo",
        "cargo check --message-format=json",
        "go test -json",
        "env FOO=1 ls",
        "printenv PATH",
    ] {
        assert!(registry.open(&invocation(command)).is_none(), "{command}");
    }
}

#[test]
fn unrecognized_output_falls_back_to_raw_grid() {
    for cmd in [
        "docker ps",
        "systemctl status foo",
        "gcloud compute instances list",
    ] {
        let mut lens = LensRegistry::default().open(&invocation(cmd)).unwrap();
        lens.push_line(&OutputLine::plain("error: permission denied"));
        lens.finish(Some(1));
        assert_eq!(lens.render(), None, "{cmd}");
    }
}

#[test]
fn aligned_headers_keep_unicode_overflow_and_missing_values_intact() {
    let layout = HeaderTable::parse("NAME   CREATED AT     UP TO DATE  PROCESS").unwrap();
    assert_eq!(
        layout.headers(),
        ["NAME", "CREATED AT", "UP TO DATE", "PROCESS"]
    );
    assert_eq!(
        layout.row("数据库服务实例甲乙  2026-12-25     yes"),
        ["数据库服务实例甲乙", "2026-12-25", "yes", ""]
    );
    assert_eq!(
        layout.row("longname 2026-12-25    no          nginx"),
        ["longname", "2026-12-25", "no", "nginx"]
    );
}

#[test]
fn secrets_in_env_http_dotenv_and_history_are_redacted_before_serialization() {
    let env_doc = document(
        "env",
        "PATH=/usr/bin\nAWS_SECRET_ACCESS_KEY=hidden-1\nLANG=en_US\nAPI_TOKEN=hidden-2\nmixed_Pass=hidden-3",
    );
    assert!(!serde_json::to_string(&env_doc).unwrap().contains("hidden-"));
    let t = table(&env_doc);
    assert_eq!(t.rows[0][0], cell("API_TOKEN"));
    for i in [0, 1, 4] {
        check_badge(&t.rows[i][1], "••••", Muted);
    }
    assert_eq!(t.rows[3], [cell("PATH"), cell("/usr/bin")]);

    // Redirect responses replace earlier headers and keep credentials masked across indent styles.
    for (cmd, pad) in [
        ("curl --head https://example.org", ""),
        ("wget -S https://example.org", "  "),
    ] {
        let http_doc = document(
            cmd,
            &format!(
                "HTTP/1.1 302 Found\nLocation: /other\n{pad}HTTP/2 200\n{pad}Set-Cookie: session=hidden-cookie\n{pad}aUtHoRiZaTiOn: Bearer hidden-token\n{pad}Content-Type: text/html"
            ),
        );
        assert!(
            !serde_json::to_string(&http_doc)
                .unwrap()
                .contains("hidden-")
        );
        assert_eq!(http_doc.summary[0].tone, Success);
        assert_eq!(
            kv_entries(&http_doc)
                .iter()
                .map(|e| e.value.as_str())
                .collect::<Vec<_>>(),
            ["••••", "••••", "text/html"]
        );
    }

    let dotenv = document(
        "cat .env",
        "HOST=example.org\nAPI_KEY=hidden-key\nexport DB_PASSWORD=hidden-pass",
    );
    assert!(!serde_json::to_string(&dotenv).unwrap().contains("hidden-"));
    assert_eq!(kv_entries(&dotenv)[0].value, "example.org");
    assert_eq!(
        (&*kv_entries(&dotenv)[1].value, kv_entries(&dotenv)[1].tone),
        ("••••", Muted)
    );

    let history = document(
        "fc -l",
        concat!(
            " 41  PASSWORD='hidden secret' TOKEN=hidden-a SECRET=hidden-b API_KEY=hidden-c run --password=hidden-d --token \"hidden value\"\n",
            " 42 curl -u 'alice:hidden words' --proxy-user=bob:hidden-proxy -H 'Authorization: Bearer hidden-e' https://example.org\n",
            " 43 cmd --token=hidden-f --password hidden-g --verbose\n",
            " 44 docker run -u 1000:1000 alpine && sudo /usr/bin/curl -H 'X: a;b' -u dev:hidden-h host; rsync -au host:path dest",
        ),
    );
    assert!(!serde_json::to_string(&history).unwrap().contains("hidden"));
    let t = table(&history);
    assert_eq!(t.columns[0].align, ColumnAlign::Right);
    let LensCell::Spans(s0) = &t.rows[0][1] else {
        panic!()
    };
    let LensCell::Spans(s1) = &t.rows[1][1] else {
        panic!()
    };
    let LensCell::Spans(s2) = &t.rows[2][1] else {
        panic!()
    };
    assert_eq!(
        s0[0].text,
        "PASSWORD=•••• TOKEN=•••• SECRET=•••• API_KEY=•••• run --password=•••• --token ••••"
    );
    assert_eq!(
        s1[0].text,
        "curl -u •••• --proxy-user=•••• -H 'Authorization: Bearer ••••' https://example.org"
    );
    assert_eq!(s2[0].text, "cmd --token=•••• --password •••• --verbose");
    let LensCell::Spans(s3) = &t.rows[3][1] else {
        panic!()
    };
    assert_eq!(
        s3[0].text,
        "docker run -u 1000:1000 alpine && sudo /usr/bin/curl -H 'X: a;b' -u •••• host; rsync -au host:path dest"
    );
}

#[test]
fn docker_status_counts_include_overflow_and_compose_logs_allow_file_flag() {
    let mut lens = LensRegistry::new()
        .open(&invocation("docker ps -a"))
        .unwrap();
    for line in [
        "CONTAINER ID   IMAGE     COMMAND   CREATED       STATUS                        PORTS    NAMES",
        "379eb252bf39   nginx     \"/run\"    2 hours ago   Up 2 hours (healthy)                   网站",
        "ab5cb9fae313   redis     \"redis\"   3 hours ago   Exited (1) 2 hours ago                 cache",
    ] {
        lens.push_line(&OutputLine::plain(line));
    }
    let repeated = OutputLine::plain(
        "351db4030d63   web       \"start\"   4 hours ago   Up 3 hours (unhealthy)        80/tcp   web",
    );
    for _ in 0..MAX_LENS_ROWS {
        lens.push_line(&repeated);
    }
    lens.finish(Some(0));
    let doc = lens.render().unwrap();
    let t = table(&doc);
    assert_eq!(t.rows.len(), 5000);
    assert_eq!(t.truncated_rows, 2);
    check_badge(&t.rows[0][4], "Up 2 hours (healthy)", Success);
    assert_eq!(t.rows[0][5], cell(""));
    assert_eq!(t.rows[0][6], cell("网站"));
    check_badge(&t.rows[1][4], "Exited (1) 2 hours ago", Error);
    check_badge(&t.rows[2][4], "Up 3 hours (unhealthy)", Warning);
    assert_eq!(
        doc.summary
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>(),
        ["5002 total", "5001 running", "1 stopped"]
    );

    // `-f` before `logs` specifies a compose file rather than follow mode.
    let logs = document(
        "docker compose -f app.yml logs",
        "web-1  | 2026-10-01T12:00:00Z [ERROR] failed\nweb-1 | INFO ready",
    );
    let LensNode::Text(spans) = logs.body else {
        panic!()
    };
    assert_eq!(
        spans.iter().map(|s| s.tone).collect::<Vec<_>>(),
        [Accent, Muted, Error, Accent, Info]
    );
    assert_eq!(spans[2].text, "[ERROR] failed\n");
}

#[test]
fn kubernetes_wide_rows_and_describe_separate_restarts_continuations_and_events() {
    let doc = document(
        "kubectl --context west get -n prod pods -o wide",
        "NAME    READY   STATUS             RESTARTS      AGE   IP\napi-1   0/1     CrashLoopBackOff   6 (30s ago)   4m    10.0.0.2\napi-2   1/1     Running            0             2m    10.0.0.3",
    );
    let t = table(&doc);
    check_badge(&t.rows[0][2], "CrashLoopBackOff", Error);
    check_badge(&t.rows[1][2], "Running", Success);
    assert_eq!(t.rows[0][3], cell("6 (30s ago)"));
    assert_eq!(t.rows[1][5], cell("10.0.0.3"));

    let describe = document(
        "kubectl -n prod describe pod api",
        "Name: api\nNamespace: prod\nLabels: app=api\n        tier=web\nStatus: Running\nConditions:\n  Ready  True\nEvents:\n  Type     Reason  Age   From     Message\n  ----     ------  ----  ----     -------\n  Warning  Failed  2m (x3 over 5m)  kubelet  Image pull failed",
    );
    let LensNode::Stack(nodes) = describe.body else {
        panic!()
    };
    let [LensNode::KeyValue(data), LensNode::Table(events)] = nodes.as_slice() else {
        panic!()
    };
    assert_eq!(data[0].entries[2].value, "app=api\ntier=web");
    assert_eq!(data[0].entries[3].tone, Success);
    assert_eq!(data[0].entries[4].value, "Ready  True");
    assert_eq!(
        events.rows[0][2..],
        [
            cell("2m (x3 over 5m)"),
            cell("kubelet"),
            cell("Image pull failed")
        ]
    );
}

#[test]
fn cloud_plan_and_json_enforce_replacement_tones_and_byte_budget() {
    let plan = document(
        "tofu plan",
        r#"
  # module.api.aws_instance.web[0] must be replaced
-/+ resource "aws_instance" "web" {
  # aws_s3_bucket.logs will be created
  + resource "aws_s3_bucket" "logs" {
  ~ resource "aws_iam_user" "app" {
  - resource "aws_s3_bucket" "old" {
Plan: 2 to add, 1 to change, 2 to destroy."#,
    );
    let changes = &sections(&plan)[0].items;
    assert_eq!(changes[0].title, "module.api.aws_instance.web[0]");
    assert_eq!(
        changes.iter().map(|i| i.tone).collect::<Vec<_>>(),
        [Warning, Success, Warning, Error]
    );
    assert_eq!(plan.summary[2].label, "2 to destroy");

    let buckets = document(
        "aws s3api list-buckets",
        r#"{"Buckets":[{"Name":"one","Tags":[{"k":"v"}]},{"Name":"two","Count":3}]}"#,
    );
    let t = table(&buckets);
    assert_eq!(labels(t), ["Name", "Tags", "Count"]);
    assert_eq!(t.rows[0], [cell("one"), cell(r#"[{"k":"v"}]"#), cell("")]);
    assert_eq!(t.rows[1], [cell("two"), cell(""), cell("3")]);

    let account = document("az account show", r#"{"name":"demo","enabled":true}"#);
    assert_eq!(kv_entries(&account)[1].value, "true");

    let mut lens = LensRegistry::new()
        .open(&invocation("aws sts get-caller-identity"))
        .unwrap();
    lens.push_line(&OutputLine::plain(r#"{"id":1}"#));
    lens.push_line(&OutputLine::plain(" ".repeat(2 * 1024 * 1024 - 9)));
    assert_eq!(kv_entries(&lens.render().unwrap())[0].value, "1");
    lens.push_line(&OutputLine::plain(""));
    lens.finish(Some(0));
    assert_eq!(lens.render(), None);
}

#[test]
fn systemd_units_and_status_stop_metadata_at_legends_and_journal() {
    let units = document(
        "systemctl list-units",
        "  UNIT          LOAD   ACTIVE SUB    DESCRIPTION\n● app.service   loaded failed failed Main web server\n\nLOAD = Reflects whether the unit definition was properly loaded.\n1 loaded units listed.",
    );
    let t = table(&units);
    assert_eq!(t.rows.len(), 1);
    assert_eq!(t.rows[0][0], cell("app.service"));
    check_badge(&t.rows[0][2], "failed", Error);
    assert_eq!(t.rows[0][4], cell("Main web server"));

    let mut lens = LensRegistry::new()
        .open(&invocation("systemctl status app"))
        .unwrap();
    for line in [
        "× app.service - Web application",
        "     Loaded: loaded (/etc/systemd/system/app.service; enabled)",
        "     Active: failed (Result: exit-code)",
        "   Main PID: 124 (code=exited, status=1/FAILURE)",
        "     CGroup: /system.slice/app.service",
        "             └─124 /bin/app",
        "",
        "Dec 09 12:01:00 node app[124]: Active: no",
    ] {
        lens.push_line(&OutputLine::plain(line));
    }
    lens.finish(Some(3));
    let doc = lens.render().unwrap();
    assert_eq!(doc.exit_status, Some(3));
    let LensNode::Stack(nodes) = doc.body else {
        panic!()
    };
    let [LensNode::KeyValue(kv), LensNode::Text(journal)] = nodes.as_slice() else {
        panic!()
    };
    assert_eq!(
        kv[0]
            .entries
            .iter()
            .map(|e| e.key.as_str())
            .collect::<Vec<_>>(),
        ["Unit", "Loaded", "Active", "Main PID", "CGroup"]
    );
    assert_eq!(kv[0].entries[2].tone, Error);
    assert_eq!(
        journal[0].text,
        "Dec 09 12:01:00 node app[124]: Active: no\n"
    );
}

#[test]
fn disk_memory_process_and_device_tables_preserve_tails_and_sparse_columns() {
    for (command, output, index, usage, tone) in [
        (
            "df -Th",
            "Filesystem Type Size Used Avail Use% Mounted on\n/dev/sda1 ext4 100G 85G 15G 85% /mnt/项目  A",
            5,
            "85%",
            Warning,
        ),
        (
            "df -h",
            "Filesystem Size Used Avail Capacity iused ifree %iused Mounted on\n/dev/disk3s1 100Gi 95Gi 5Gi 95% 433k 51M 1% /mnt/项目  A",
            4,
            "95%",
            Error,
        ),
    ] {
        let doc = document(command, output);
        let t = table(&doc);
        assert_eq!(t.columns[index].align, ColumnAlign::Right);
        check_badge(&t.rows[0][index], usage, tone);
        assert_eq!(t.rows[0].last(), Some(&cell("/mnt/项目  A")));
    }

    let mem = document(
        "free -h",
        "               total        used        free      shared  buff/cache   available\nMem:            15Gi       4.0Gi       3.0Gi       120Mi       8.0Gi        10Gi\nSwap:          2.0Gi          0B       2.0Gi",
    );
    let t = table(&mem);
    assert_eq!(t.rows[0][6], cell("10Gi"));
    assert_eq!(t.rows[1][3], cell("2.0Gi"));
    assert_eq!(t.rows[1][6], cell(""));

    let ps = document(
        "ps aux",
        "USER PID %CPU %MEM VSZ RSS TTY STAT START TIME COMMAND\nroot 42 1.0 0.4 8192 256 ? S 12:00 0:03 server --name  a",
    );
    assert_eq!(table(&ps).columns[1].align, ColumnAlign::Right);
    assert_eq!(table(&ps).rows[0].last(), Some(&cell("server --name  a")));

    let lsblk = document(
        "lsblk",
        "NAME MAJ:MIN RM SIZE RO TYPE MOUNTPOINTS\n│ └─data 253:0 0 40G 0 lvm /mnt/a b",
    );
    assert_eq!(table(&lsblk).rows[0][0], cell("│ └─data"));
    assert_eq!(table(&lsblk).rows[0][6], cell("/mnt/a b"));
}

#[test]
fn network_sockets_routes_dns_and_firewall_keep_optional_fields_and_sections() {
    let ss = document(
        "ss -tulnp",
        "Netid State Recv-Q Send-Q Local Address:Port Peer Address:Port Process\ntcp LISTEN 0 128 [::]:22 [::]:* users:((\"sshd\",pid=441,fd=4))\nudp UNCONN 0 0 0.0.0.0:68 0.0.0.0:*",
    );
    let t = table(&ss);
    check_badge(&t.rows[0][1], "LISTEN", Success);
    assert_eq!(t.rows[0][2], cell("[::]:22"));
    assert_eq!(t.rows[0][4], cell("users:((\"sshd\",pid=441,fd=4))"));
    assert_eq!(t.rows[1][4], cell(""));

    let route = document(
        "ip r",
        "default via 10.0.0.1 dev eth0 proto dhcp metric 50\n10.0.0.0/24 dev eth0 proto kernel scope link src 10.0.0.2",
    );
    assert_eq!(table(&route).rows[0][6], cell("50"));
    assert_eq!(
        table(&route).rows[1][1..],
        [
            cell(""),
            cell("eth0"),
            cell("kernel"),
            cell("link"),
            cell("10.0.0.2"),
            cell("")
        ]
    );

    let lsof = document(
        "lsof -i :80",
        "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nnginx 122 root 4u IPv4 231 0t0 TCP *:80 (LISTEN)\nweb 234 dev 6u IPv6 451 0t0 TCP [::1]:80 (ESTABLISHED)",
    );
    check_badge(&table(&lsof).rows[0][6], "*:80 (LISTEN)", Success);
    check_badge(&table(&lsof).rows[1][6], "[::1]:80 (ESTABLISHED)", Info);

    let ping = document(
        "ping6 host",
        "--- host ping statistics ---\n4 packets transmitted, 3 received, 25% packet loss, time 3000ms\nrtt min/avg/max/mdev = 1.0/2.0/3.0/0.5 ms",
    );
    assert_eq!(kv_entries(&ping)[3].tone, Warning);
    assert_eq!(kv_entries(&ping)[4].value, "1.0/2.0/3.0 ms");

    let dig = document(
        "dig example.org MX",
        ";; ANSWER SECTION:\nexample.org. 300 IN MX 10 mx.example.org.\n;; AUTHORITY SECTION:\nexample.org. 90 IN NS ns.example.org.\n;; Query time: 12 msec\n;; SERVER: 127.0.0.1#53",
    );
    assert_eq!(table(&dig).rows.len(), 1);
    check_badge(&table(&dig).rows[0][3], "MX", Accent);
    assert_eq!(table(&dig).rows[0][4], cell("10 mx.example.org."));

    let iptables = document(
        "iptables -nL",
        "Chain INPUT (policy ACCEPT)\nDROP tcp -- 0.0.0.0/0 0.0.0.0/0 tcp dpt:23",
    );
    check_badge(&table(&iptables).rows[0][1], "DROP", Error);
    let ufw = document("ufw status numbered", "[ 1] 443/tcp  LIMIT  Anywhere");
    check_badge(&table(&ufw).rows[0][1], "LIMIT", Warning);
}

#[test]
fn git_status_log_branch_and_sync_resolve_paths_and_decorations() {
    let porcelain = document(
        "git -C ./src status --porcelain",
        "R  old.rs -> new file.rs\n M ./lib.rs\n?? assets/icon.png",
    );
    let encoded = serde_json::to_vec(&porcelain).unwrap();
    let porcelain: LensDocument = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(porcelain.lens_id, "git.status");
    let items = &sections(&porcelain)[0].items;
    assert_eq!(items[0].detail.as_deref(), Some("old.rs"));
    assert_eq!(
        items[0].target.as_ref().unwrap().path,
        "/repo/src/new file.rs"
    );
    assert_eq!(items[1].badge, " M");
    assert_eq!(
        resolve_path_target("~/./a", Some("/repo"), Some(17), Some(3)),
        target("~/a", Some(17), Some(3))
    );

    let long_status = document(
        "git status",
        "On branch main\nChanges to be committed:\n\tnew file:   src/new.rs\n\nChanges not staged for commit:\n\tmodified:   src/lib.rs",
    );
    assert_eq!(long_status.subtitle.as_deref(), Some("main"));
    assert_eq!(sections(&long_status)[0].items[0].tone, Success);
    assert_eq!(sections(&long_status)[1].items[0].tone, Warning);

    let log = document(
        "git log --oneline",
        "1a2b3c4 (HEAD -> main, origin/main) Add parser\nf87aa05 Keep (nested) words",
    );
    assert_eq!(labels(table(&log)), ["Commit", "Refs", "Subject"]);
    check_badge(&table(&log).rows[0][1], "HEAD -> main, origin/main", Info);
    assert_eq!(table(&log).rows[1][2], cell("Keep (nested) words"));

    let branch = document(
        "git branch -vv",
        "* main    7ad380a [origin/main: ahead 2] Ship release\n  feature 11adac2 Start work",
    );
    check_badge(&table(&branch).rows[0][0], "main", Success);
    assert_eq!(table(&branch).rows[0][2], cell("origin/main: ahead 2"));

    let pull = document(
        "git pull",
        " * [new branch] dev -> origin/dev\n   abc..def main -> origin/main\n + abc...def test -> origin/test\n - [deleted] (none) -> origin/old\n ! [rejected] head -> main",
    );
    assert_eq!(
        sections(&pull)[0]
            .items
            .iter()
            .map(|i| i.tone)
            .collect::<Vec<_>>(),
        [Success, Info, Warning, Warning, Error]
    );

    let ls_files = document("git -C pkg -C src ls-files", "a.rs\nb.rs");
    assert_eq!(
        table(&ls_files).rows[1][0],
        link("b.rs", "/repo/pkg/src/b.rs")
    );
}

#[test]
fn git_diff_stat_blame_and_unified_hunks_preserve_targets_and_headers() {
    let diff = document(
        "git -C app show --raw --stat",
        " src/{a => b}.rs | 12 +++++---\n 1 file changed, 10 insertions(+), 2 deletions(-)",
    );
    assert_eq!(diff.lens_id, "git.diff_stat");
    assert_eq!(
        table(&diff).rows[0][0],
        link("src/{a => b}.rs", "/repo/app/src/b.rs")
    );
    assert_eq!(diff.summary[1].label, "10 insertions(+)");

    let blame = document(
        "git -C app blame -L 7,8 -- 'src/a b.rs'",
        "^febca012 (Alice Kay 2026-08-01 12:00:00 +0000   7)     foo();",
    );
    let LensCell::Spans(code) = &table(&blame).rows[0][3] else {
        panic!()
    };
    assert_eq!(code[0].text, "    foo();");
    assert_eq!(
        code[0].target,
        target("/repo/app/src/a b.rs", Some(7), None)
    );

    // Hunk lines starting with `---` / `+++` must not start a new file section.
    let patch = document(
        "git diff",
        "--- a/foo\n+++ b/foo\n@@ -2 +2,2 @@ foo\n--- old\n+++ new\n+next\n--- a/bar\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone",
    );
    let files = sections(&patch);
    assert_eq!(files[0].title.as_deref(), Some("foo"));
    assert_eq!(files[0].items[1].tone, Error);
    assert_eq!(files[0].items[2].tone, Success);
    assert_eq!(files[1].items[1].target, target("/repo/bar", Some(1), None));
    assert_eq!(
        (&*patch.summary[0].label, &*patch.summary[1].label),
        ("+2", "-2")
    );
}

#[test]
fn forge_handles_aligned_headers_and_empty_tsv_fields() {
    let prs = document(
        "gh -R team/app pr list",
        "ID   TITLE          BRANCH   STATE\n#2   New feature    fix      MERGED",
    );
    assert_eq!(table(&prs).rows[0][1], cell("New feature"));
    check_badge(&table(&prs).rows[0][3], "MERGED", Accent);

    let issues = document("gh issue list", "3\tOPEN\tFix crash\t\t2026-11-02");
    check_badge(&table(&issues).rows[0][1], "OPEN", Success);
    assert_eq!(
        table(&issues).rows[0][2..],
        [cell("Fix crash"), cell(""), cell("2026-11-02")]
    );
}

#[test]
fn test_runners_and_diagnostics_bind_locations_and_ignore_footers() {
    for (cmd, output, first, last) in [
        (
            "cargo test",
            "test a ... ok\ntest b ... FAILED\ntest c ... ignored",
            "a",
            "1 ignored",
        ),
        (
            "python3 -m pytest -v",
            "test_x.py::a PASSED [ 33%]\ntest_x.py::b ERROR [ 66%]\ntest_x.py::c XFAIL [100%]",
            "test_x.py::a",
            "1 skipped",
        ),
        (
            "go test ./...",
            "ok  example.org/a 0.01s\nFAIL example.org/b 0.02s\n? example.org/c [no test files]",
            "example.org/a",
            "1 skipped",
        ),
    ] {
        let doc = document(cmd, output);
        let items = &sections(&doc)[0].items;
        assert_eq!(items[0].title, first);
        assert_eq!(
            items.iter().map(|i| i.tone).collect::<Vec<_>>(),
            [Success, Error, Muted],
            "{cmd}"
        );
        assert_eq!(doc.summary[2].label, last);
    }

    let clippy = document(
        "cargo clippy",
        "warning: unused variable\n --> src/lib.rs:4:9\nerror[E0308]: mismatched types\n --> src/main.rs:8:13\nerror: could not compile app due to 1 previous error",
    );
    let items = &sections(&clippy)[0].items;
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0].target,
        target("/repo/src/lib.rs", Some(4), Some(9))
    );
    assert_eq!(items[1].badge, "error[E0308]");

    let tsc = document(
        "tsc",
        "src/a.ts(12,5): error TS2322: wrong type\nsrc/b.ts:1:3 - error TS1005: expected ;\nsrc/a.ts:7:2 - warning TS1234: unused",
    );
    let groups = sections(&tsc);
    assert_eq!(groups[0].title.as_deref(), Some("src/a.ts"));
    assert_eq!(
        groups[0].items[0].target,
        target("/repo/src/a.ts", Some(12), Some(5))
    );
    assert_eq!(groups[0].items[1].tone, Warning);

    let cmake = document(
        "cmake --build out",
        "[1/2] Building app\nsrc/a.c:5:3: warning: unused\nsrc/b.c:1:4: error: unknown identifier",
    );
    let items = &sections(&cmake)[0].items;
    assert_eq!(items[0].title, "Building app");
    assert_eq!(items[1].tone, Warning);
    assert_eq!(items[2].target, target("/repo/src/b.c", Some(1), Some(4)));
}

#[test]
fn file_search_archive_and_cert_parsers_keep_identity_and_continuations() {
    let ls = document(
        "ll",
        "total 8\ndrwxr-xr-x  2 me staff 4096 Jan  2 12:15 src\nlrwxr-xr-x  1 me staff 3 Jan  2 12:20 my link -> src",
    );
    check_badge(&table(&ls).rows[1][0], "lrwxr-xr-x", Accent);
    assert_eq!(
        table(&ls).rows[1][6],
        link("my link -> src", "/repo/my link")
    );

    let bsd_stat = document(
        "stat 'my file'",
        r#"16777234 2091 -rw-r--r-- 1 eva staff 0 42 "Jan 10 10:00:00 2026" "Jan 11 12:00:00 2026" "Jan 12 13:00:00 2026" "Jan 09 12:00:00 2026" 4096 8 0 my file"#,
    );
    assert_eq!(kv_entries(&bsd_stat)[0].value, "my file");
    assert_eq!(kv_entries(&bsd_stat)[6].value, "Jan 11 12:00:00 2026");

    let rg = document("rg foo", "a.rs:9:3:  foo: x\nb.rs:1:foo\na.rs:14:foo!");
    let hits = sections(&rg);
    assert_eq!(hits[0].title.as_deref(), Some("a.rs"));
    assert_eq!(
        hits[0].items[0].target,
        target("/repo/a.rs", Some(9), Some(3))
    );
    assert_eq!(hits[0].items[1].badge, "14");
    assert_eq!(hits[1].items[0].target, target("/repo/b.rs", Some(1), None));

    let zip = document(
        "unzip -l x.zip",
        "Archive: x.zip\n Length   Date   Time  Name\n--------\n  231  2026-01-23 13:45 lib/a b\n--------\n 231    1 file",
    );
    assert_eq!(table(&zip).rows.len(), 1);
    assert_eq!(table(&zip).rows[0][3], cell("lib/a b"));
    assert_eq!(zip.summary[0].label, "231 bytes");

    let cert = document(
        "openssl x509 -noout -text",
        "Serial Number:\n 01:ab\nSignature Algorithm: sha256WithRSAEncryption\nIssuer: CN = CA\nNot Before: Jan 1 00:00:00 2025 GMT\nNot After : Jan 1 00:00:00 2027 GMT\nSubject: CN = a.test\nX509v3 Subject Alternative Name:\n DNS:a.test, DNS:b.test\nSignature Algorithm: sha256WithRSAEncryption",
    );
    assert_eq!(kv_entries(&cert)[0].value, "01:ab");
    assert_eq!(kv_entries(&cert)[6].value, "DNS:a.test, DNS:b.test");
}

#[test]
fn ops_gpu_pairs_and_zpool_status_split_summary_from_tables() {
    let gpu = document(
        "nvidia-smi",
        r#"
+-----------------------------------------------------------------------------+
| GPU  Name              Persistence-M | Bus-Id Disp.A | Volatile Uncorr. ECC |
|   0  NVIDIA RTX A6000            Off | 01:00.0   Off |                  Off |
| 42%   74C    P0     125W / 300W      | 321MiB / 49140MiB | 92% Default |
|   1  NVIDIA RTX A6000            Off | 02:00.0   Off |                  Off |
| 50%   85C    P0     292W / 300W      | 991MiB / 49140MiB | 99% Default |
| Processes: |
| GPU GI CI  PID Type Process name   GPU Memory |
|  1 N/A N/A 3124 C   /opt/my worker    600MiB |
"#,
    );
    let LensNode::Stack(nodes) = &gpu.body else {
        panic!()
    };
    let [LensNode::Table(gpus), LensNode::Table(processes)] = nodes.as_slice() else {
        panic!()
    };
    check_badge(&gpus.rows[0][2], "74C", Info);
    check_badge(&gpus.rows[1][2], "85C", Error);
    assert_eq!(processes.rows[0][3], cell("/opt/my worker"));

    let zpool = document(
        "zpool status",
        "  pool: tank\n state: DEGRADED\n  scan: scrub repaired 0B\nconfig:\n NAME STATE READ WRITE CKSUM\n tank DEGRADED 0 0 0\n  sda FAULTED 1 2 3\nerrors: No known data errors",
    );
    let LensNode::Stack(nodes) = &zpool.body else {
        panic!()
    };
    let [LensNode::KeyValue(info), LensNode::Table(devices)] = nodes.as_slice() else {
        panic!()
    };
    assert_eq!(info[0].entries[1].tone, Warning);
    check_badge(&devices.rows[1][1], "FAULTED", Error);
}

#[test]
fn structured_tables_yaml_and_docs_reject_plain_text_and_respect_bounds() {
    for (cmd, output) in [
        (
            "psql -c 'select * from t'",
            " id | name\n----+-----\n 1 | Ada Lovelace\n(1 row)",
        ),
        (
            "duckdb db 'select * from t'",
            "┌────┬──────┐\n│ id │ name │\n├────┼──────┤\n│ 1 │ Ada Lovelace │\n└────┴──────┘",
        ),
        ("xsv table people.csv", "id  name\n1   Ada Lovelace"),
    ] {
        let doc = document(cmd, output);
        assert_eq!(labels(table(&doc)), ["id", "name"]);
        assert_eq!(table(&doc).rows, [vec![cell("1"), cell("Ada Lovelace")]]);
    }

    let yaml = document("yq .", "---\nname: stage\nreplicas: 2");
    assert_eq!(kv_entries(&yaml)[1].value, "2");
    raw_grid("cat main.rs", "fn main() {\n    run();\n}");
    raw_grid("app --help", "Commands:\n  run   Start the program");

    let help = document(
        "git diff --help",
        "Usage: git diff [OPTIONS]\nOptions:\n  -u, --unified  Show hunks",
    );
    assert_eq!(kv_sections(&help)[1].entries[0].key, "-u, --unified");

    let capped = document(
        "man ls",
        &format!("DESCRIPTION\n{}", "    content\n".repeat(MAX_LENS_ROWS + 1)),
    );
    assert_eq!(kv_sections(&capped)[0].entries.len(), MAX_LENS_ROWS);

    let cal = document(
        "cal 1 2027",
        "    January 2027\nSu Mo Tu We Th Fr Sa\n                1  2\n 3  4  5  6  7  8  9",
    );
    assert_eq!(table(&cal).rows[0][5], cell("1"));
    let ncal = document(
        "ncal 1 2027",
        "January 2027\nMo    4 11 18 25\nTu    5 12 19 26\nWe    6 13 20 27\nTh    7 14 21 28\nFr 1  8 15 22 29\nSa 2  9 16 23 30\nSu 3 10 17 24 31",
    );
    assert_eq!(table(&ncal).rows[0][4], cell("1"));
    assert_eq!(table(&ncal).rows[4][6], cell("31"));
}
