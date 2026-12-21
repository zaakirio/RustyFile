#!/bin/sh
set -eu
id=$(docker run -d --rm --tmpfs /config:uid=1000,gid=1000 --tmpfs /data:uid=1000,gid=1000 -p 127.0.0.1::80 "$1")
trap 'docker logs "$id" || true; docker stop -t 5 "$id" >/dev/null || true' EXIT
addr=$(docker port "$id" 80/tcp)
# Docker can accept and reset connections before the server binds its socket.
health=$(curl -fsS --max-time 3 --retry 8 --retry-delay 1 --retry-all-errors "http://$addr/api/health")
printf '%s\n' "$health" | grep -q '"ok"'
curl -fsS --max-time 5 "http://$addr/" | grep -q '/assets/'
echo "PASS container health and embedded client"
