#!/bin/sh
# Run from this directory as root on the dedicated Alpine origin.
set -eu
apk add --no-cache coreutils nginx openssl python3 ca-certificates curl acme.sh
base=/srv/uflinux
conf=/etc/uflinux-repo
mkdir -p "$base"/incoming "$base"/seed-v3/apps "$base"/seed-v3/kernel "$conf"/keys
test -x "$conf/bin/apk"
test -s "$conf/keys/uflinux-2026.ec384.pub"
id repo-publish >/dev/null 2>&1 || adduser -S -D -H -s /sbin/nologin repo-publish
grep -q "^repo-read:" /etc/group || addgroup -S repo-read
id -Gn repo-publish | tr ' ' '\n' | grep -Fxq repo-read || addgroup repo-publish repo-read
for dir in live objects status; do
    mkdir -p "$base/$dir"
    chown repo-publish "$base/$dir"
done
for project in uflinux apps kernel apps-extra; do
    account=repo-$project
    id "$account" >/dev/null 2>&1 || adduser -D -H -h "/incoming/$project" -s /sbin/nologin "$account"
    mkdir -p "$base/incoming/$project"
    chown "$account:repo-read" "$base/incoming/$project"
    chmod 2770 "$base/incoming/$project"
    # OpenSSH rejects Alpine's locked accounts even for key login.
    printf '%s:*\n' "$account" | chpasswd -e
    ssh-keygen -lf "$conf/$project.pub"
    chmod 644 "$conf/$project.pub"
    cp "$conf/$project.pub" "$conf/$account.authorized"
done
# End the global config with a Match block. Alpine includes drop-ins before
# its global Subsystem line, where a Match block would invalidate the file.
cat > "$conf/sftp.conf" <<'END'
Match User repo-uflinux,repo-apps,repo-kernel,repo-apps-extra
    ChrootDirectory /srv/uflinux
    AuthorizedKeysFile /etc/uflinux-repo/%u.authorized
    AuthenticationMethods publickey
    DisableForwarding yes
    PermitTTY no
    PermitUserRC no
    ForceCommand internal-sftp -u 0027 -P symlink,hardlink,setstat,fsetstat,lsetstat
END
if ! grep -Fxq "Include $conf/sftp.conf" /etc/ssh/sshd_config; then
    cp -p /etc/ssh/sshd_config "$conf/sshd_config.original"
    printf '\nInclude %s/sftp.conf\n' "$conf" >> /etc/ssh/sshd_config
fi
sshd -t
rc-service sshd reload
mkdir -p /etc/acme
chmod 700 /etc/acme
if [ "$PWD" != "$conf" ]; then cp pending.html acme-issue acme-reload "$conf/"; fi
chmod 700 "$conf/acme-issue" "$conf/acme-reload"
install -m 700 acme-renew /etc/periodic/weekly/uflinux-acme
if [ -f /etc/periodic/daily/uflinux-acme ]; then rm /etc/periodic/daily/uflinux-acme; fi
rc-update add crond default
rc-service crond status >/dev/null || rc-service crond start
domainkey=/etc/acme/repo.uflinux.org_ecc/repo.uflinux.org.key
if [ ! -e "$domainkey" ]; then
    (umask 077; acme.sh --home /usr/share/acme.sh --config-home /etc/acme --server letsencrypt \
        --create-domain-key -d repo.uflinux.org --keylength ec-384)
fi
if [ ! -e "$conf/origin.pem" ]; then
    (umask 077; cp "$domainkey" "$conf/origin.key"
     openssl req -x509 -new -days 14 -key "$domainkey" -out "$conf/origin.pem" \
       -subj /CN=repo.uflinux.org -addext subjectAltName=DNS:repo.uflinux.org)
fi
if [ -e /etc/nginx/http.d/default.conf ]; then mv /etc/nginx/http.d/default.conf "$conf/nginx-default.original"; fi
cp nginx.conf /etc/nginx/http.d/uflinux.conf
nginx -t
rc-update add nginx default
if rc-service nginx status >/dev/null; then rc-service nginx reload; else rc-service nginx start; fi
if [ -e ../feed.py ]; then
    cp ../feed.py activate.py stage.py index.html "$conf/"
fi
cp uflinux-repo /etc/init.d/uflinux-repo
chmod 755 /etc/init.d/uflinux-repo
touch /var/log/uflinux-repo.log
chown repo-publish /var/log/uflinux-repo.log
rc-update add uflinux-repo default
rc-service uflinux-repo restart
if [ -s "$conf/download.pem" ]; then
    sh ./install-downloads
fi
