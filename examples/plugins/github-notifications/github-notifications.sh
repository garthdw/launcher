#!/bin/sh
# Every request carries the token in `context.settings`. It goes to curl over stdin, since other
# users of the Mac can read a command's arguments, and to nothing else.
read -r request
id=$(printf '%s' "$request" | jq .id)
token=$(printf '%s' "$request" | jq -r .context.settings.token)

if ! answer=$(printf 'header = "Authorization: Bearer %s"\n' "$token" |
  curl -sS --fail --max-time 10 --config - https://api.github.com/notifications 2>&1); then
  jq -cn --argjson id "$id" --arg error "$answer" '{id: $id, error: $error}'
  exit
fi

printf '%s' "$answer" | jq -c --argjson id "$id" '
  map({
    title: .subject.title,
    subtitle: .repository.full_name,
    action: {open_url: (
      (.subject.url // .repository.html_url)
      | sub("api\\.github\\.com/repos"; "github.com") | sub("/pulls/"; "/pull/")
    )}
  })
  | if length == 0 then [{title: "No unread notifications"}] else . end
  | {id: $id, items: .}'
