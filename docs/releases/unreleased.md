# Unreleased

macOS `sed -i ''`, an in-place edit without a backup file, is now read the way macOS sed reads it: the empty word is the backup suffix and the next word is the script. A script that mentions a credential or environment file, such as `sed -i '' 's|app/.env.local|app/.env.untracked|' env_test.go`, therefore no longer refuses the edit as a read of that file. The files after the script are still checked, so `sed -i '' 's/x/y/' .env` and GNU-style `sed -i 's/x/y/' .env` stay refused, and other `sed` spellings are checked as before.
