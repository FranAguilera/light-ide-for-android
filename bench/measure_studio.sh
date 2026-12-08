#!/usr/bin/env bash
# Measures Android Studio while it opens a project, for a side-by-side with
# Light IDE for Android. Start this, then open the project in Android Studio.
# Press Ctrl-C once the status bar is quiet (sync and indexing finished).
#
#   bench/measure_studio.sh bigco
#
# The argument is the project name as Android Studio shows it. Memory is the
# sum of Android Studio and the Java processes it starts (Gradle and Kotlin
# daemons), as Activity Monitor reports it. For a
# clean number, close other projects and quit Android Studio first.
set -euo pipefail
project="${1:-bigco}"
log=$(ls -t "$HOME"/Library/Logs/Google/AndroidStudio*/idea.log 2>/dev/null | head -1)
start_line=$(wc -l < "$log" | tr -d ' ')
start=$(date +%s)
peak=0

report() {
    echo
    echo "Watched for $(( $(date +%s) - start )) s. Peak memory: ${peak} MB"
    echo "From Android Studio's log for '$project':"
    tail -n +"$start_line" "$log" \
        | grep -E "$project" \
        | grep -i -E "Unindexed files update took" \
        | cut -c1-200 || echo "  (nothing logged for that project name)"
    echo "Gradle sync:"
    tail -n +"$start_line" "$log" | grep -E "Gradle sync (finished|failed) in" | cut -c1-200 || true
    exit 0
}
trap report INT

echo "Sampling every 2 s. Open the project in Android Studio now; Ctrl-C when it has settled."
while true; do
    # Memory as Activity Monitor shows it (resident size alone under-reports
    # once macOS starts compressing or swapping).
    pids=$(ps -axo pid,command \
        | grep -E "Android Studio.app/Contents/(MacOS/studio|jbr/Contents/Home/bin/java)" \
        | grep -v grep | awk '{ printf "%s ", $1 }')
    now=$(top -l 1 -stats pid,mem 2>/dev/null | awk -v pids="$pids" '
        BEGIN { n = split(pids, list, " "); for (i = 1; i <= n; i++) want[list[i]] = 1 }
        ($1 in want) { v = $2; sub(/[+-]+$/, "", v); u = substr(v, length(v)); sub(/[KMG]$/, "", v)
                       sum += (u == "G" ? v * 1024 : u == "K" ? v / 1024 : v) }
        END { printf "%d", sum }')
    [ "${now:-0}" -gt "$peak" ] && peak=$now
    printf "\r%5d s   now %6d MB   peak %6d MB" $(( $(date +%s) - start )) "${now:-0}" "$peak"
    sleep 2
done
