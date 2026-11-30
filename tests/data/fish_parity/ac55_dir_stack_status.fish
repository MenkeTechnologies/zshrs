set -l r $PWD
mkdir a b
pushd; echo st=$status; echo (count $dirstack)
popd; echo st=$status
cd ''; echo st=$status
cd a b 2>/dev/null; echo st=$status
cd -- a; echo (basename $PWD); cd ..
pushd a >/dev/null; pushd ../b >/dev/null; echo (count $dirstack)
dirs | string replace -a $r R
pushd +1 | string replace -a $r R; echo (basename $PWD)
popd >/dev/null; popd >/dev/null; popd 2>/dev/null; echo st=$status
