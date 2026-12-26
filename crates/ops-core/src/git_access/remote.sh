# Fixed POSIX script on an explicitly trusted server. Only the Git transport
# receives the header. Never run an authenticated Git inside an existing tree.
set -eu
umask 077
cd /
IFS= read -r auth
exec </dev/null
action=$1 url=$2 dest=$3 branch=$4 commit=$5
fail() { printf '%s\n' "$1" >&2; exit 1; }
command -v git >/dev/null || fail "Git is not installed on the SSH server"
git_safe() {
    git -c core.hooksPath=/dev/null -c submodule.recurse=false -c credential.helper= \
        -c http.followRedirects=false -c protocol.allow=never -c protocol.https.allow=always "$@"
}
remote() {
    case "$url" in
        git@*)
            case "$auth" in /*/.ssh/*) ;; *) fail "Invalid SSH identity" ;; esac
            case "$auth" in *[!A-Za-z0-9_./-]*) fail "Invalid SSH identity" ;; esac
            [ -f "$auth" ] && [ -r "$auth" ] || fail "SSH identity unavailable"
            GIT_SSH_VARIANT=ssh \
            GIT_SSH_COMMAND="ssh -F /dev/null -o BatchMode=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o StrictHostKeyChecking=yes -o UpdateHostKeys=no -i $auth" \
                git_safe -c protocol.https.allow=never -c protocol.ssh.allow=always "$@"
            ;;
        https://*)
            BLS_HEADER="Authorization: Basic $auth" git_safe --config-env=http.extraHeader=BLS_HEADER "$@"
            ;;
        *) fail "Invalid Git transport" ;;
    esac
    unset auth
}
case "$action" in
    branches)
        remote ls-remote --symref -- "$url" HEAD 'refs/heads/*'
        exit 0 ;;
    clone)
        [ ! -e "$dest" ] && [ ! -L "$dest" ] || fail "Clone destination already exists"
        if [ -n "$branch" ]; then
            remote clone --no-recurse-submodules --branch "$branch" -- "$url" "$dest"
        else
            remote clone --no-recurse-submodules -- "$url" "$dest"
        fi
        exit 0 ;;
    pull|push) ;;
    *) exit 2 ;;
esac

# Require the specified checkout itself, not a repository inherited from a parent.
check_checkout() {
    [ -d "$dest/.git" ] && [ ! -L "$dest/.git" ] || fail "Expected a Git checkout"
    [ "$(git_safe -C "$dest" config --local --get-all remote.origin.url)" = "$url" ] || fail "Origin does not match the authorized repository"
    [ "$(git_safe -C "$dest" symbolic-ref HEAD)" = "refs/heads/$branch" ] || fail "Checkout branch does not match"
}
check_checkout
scratch=$(mktemp -d /tmp/bls-git.XXXXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
git_safe init -q --bare "$scratch"
ref="refs/heads/$branch"
if [ "$action" = pull ]; then
    status=$(git_safe -C "$dest" status --porcelain)
    [ -z "$status" ] || fail "Working tree has local changes"
    remote -C "$scratch" fetch --no-tags -- "$url" "$ref:$ref"
    check_checkout
    status=$(git_safe -C "$dest" status --porcelain)
    [ -z "$status" ] || fail "Working tree has local changes"
    git_safe -c protocol.file.allow=always -C "$dest" fetch --no-tags -- "$scratch" "$ref:refs/remotes/origin/$branch"
    git_safe -C "$dest" merge --ff-only --no-autostash FETCH_HEAD
    git_safe -C "$dest" rev-parse HEAD
else
    [ "$(git_safe -C "$dest" rev-parse HEAD)" = "$commit" ] || fail "HEAD changed; inspect before pushing"
    git_safe -c protocol.file.allow=always -C "$scratch" fetch --no-tags -- "$dest" "$ref:$ref"
    [ "$(git_safe -C "$scratch" rev-parse "$ref")" = "$commit" ] || fail "Branch changed before push"
    remote -C "$scratch" push --porcelain -- "$url" "$commit:$ref"
fi
