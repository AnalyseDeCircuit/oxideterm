// stdout goes straight to the record reader. Only a bounded diagnostic and the
// producer status follow it, even when the last line had no newline. Keep the
// generated commands on one line for persistent shells.
macro_rules! runner {
    () => {
        concat!(
            "oxide_run() { { \"$@\" 2>&1 >&3; printf '\\n__OXIDE_EXIT__\\t%d\\n' \"$?\"; } | LC_ALL=C awk '",
            r#"/^__OXIDE_EXIT__\t/ { rc=$2+0; next } "#,
            r#"NF && (!msg || tolower($0) ~ /permission denied|operation not permitted|failed to connect to bus|not been booted with systemd|invalid option|unknown option/) { msg=substr($0,1,512); gsub(/[\r\t]/," ",msg) } "#,
            r#"END { printf "\n__OXIDE_RC__\t%d\t%s\n",rc+0,msg }' ; } 3>&1; "#,
        )
    };
}

// LC_ALL=C makes length count bytes. Charge CRLF even without a PTY. Drain
// after overflow: closing the pipe early would replace the real exit status
// with SIGPIPE and lose diagnostics.
macro_rules! rows {
    () => {
        concat!(
            r#"function emit(row, n) { n=length(row)+2; if (used+n>kb*1024) full=cut=1; if (!full) { used+=n; print row } } "#,
            crate::bounded::status!(),
        )
    };
}

macro_rules! status {
    () => {
        concat!(
            r#"function finish(tool) { if (cut) print "__OXIDE_" tool "_TRUNCATED__"; if (rc) print "__OXIDE_" tool "_ERROR__\t" msg } "#,
            r#"/^__OXIDE_RC__\t/ { if (!rc) { rc=$2+0; msg=substr($0,index($0,"\t")+length($2)+2) } next } "#,
        )
    };
}

// Native Windows snapshots have the same wire limits as the POSIX probes.
macro_rules! windows_rows {
    ($tool:literal, $kb:literal) => {
        concat!(
            "$script:oxideLeft=",
            $kb,
            "KB;",
            "function Write-OxideRow([string]$row){",
            "$size=[Text.Encoding]::UTF8.GetByteCount($row)+2;",
            "if($script:oxideLeft -ge $size){$script:oxideLeft-=$size;Write-Output $row}",
            "elseif($script:oxideLeft -ge 0){$script:oxideLeft=-1;Write-Output '__OXIDE_",
            $tool,
            "_TRUNCATED__'}};"
        )
    };
}

pub(crate) use {rows, runner, status, windows_rows};

#[cfg(all(test, unix))]
pub(crate) fn capture(script: &str, stubs: &str, section: &str) -> String {
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", &format!("{stubs}\n{script}")])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.len() + stdout.lines().count() < 256 * 1024);
    assert!(stdout.ends_with(&format!("==={section}_END===\n")));
    stdout
}
