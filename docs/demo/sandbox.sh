# The world of docs/demo/terminal.tape: a copy of the demo project (docs/demo/project) as a git
# repository, in a home of its own, with deslopy on the PATH. Nothing of the real machine shows.
#
#   env -i TERM=$TERM DESLOPY_DEMO_BIN=target/release/deslopy bash --rcfile docs/demo/sandbox.sh

demo=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
bin=$(realpath "$DESLOPY_DEMO_BIN")
HOME=$(mktemp -d) && export HOME LANG=C.UTF-8 GIT_PAGER=cat PATH=$HOME/.local/bin:/usr/bin:/bin
mkdir -p ~/.local/bin && cp "$bin" ~/.local/bin/deslopy
cp -r "$demo/project" ~/orders && cd ~/orders || return
export GIT_AUTHOR_NAME=demo GIT_AUTHOR_EMAIL=demo@example.com
export GIT_COMMITTER_NAME=demo GIT_COMMITTER_EMAIL=demo@example.com
git init -q && git apply -R "$demo/history.patch" && git add -A && git commit -qm orders
git apply "$demo/history.patch" && git commit -qam "add pickup and post"
PS1='\[\e[1;36m\]~/orders\[\e[0m\] $ '
clear
