#!/bin/sh
set -eu
id=$(docker run -d --rm --tmpfs /config:uid=1000,gid=1000 --tmpfs /data:uid=1000,gid=1000 -p 127.0.0.1::80 "$1")
trap 'docker logs "$id" || true; docker stop -t 5 "$id" >/dev/null || true' EXIT
addr=$(docker port "$id" 80/tcp)
curl -fsS --retry 8 --retry-connrefused --retry-delay 1 "http://$addr/api/health" | grep -q '"ok"'
curl -fsS "http://$addr/" | grep -q '/assets/'
