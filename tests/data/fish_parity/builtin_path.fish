# path's filters, --all, --unique, extensions, and builtin realpath.
mkdir -p d/sub; touch d/a.txt d/b.TXT d/-x d/noext; ln -s a.txt d/link; ln -s nowhere d/dead; chmod +x d/noext
cd d
path filter -f *; echo $status
path filter -d *; echo $status
path filter -l *; echo $status
path filter -fx *; echo $status
path filter --type file,dir --perm exec *; echo $status
path filter -v -f *; echo $status
path filter --all a.txt b.TXT; echo $status
path filter --all a.txt gone; echo $status
path filter --all -d sub a.txt; echo $status
path filter -- -x; echo $status
path is -d sub a.txt; echo $status
path is a.txt gone; echo $status
path is gone; echo $status
path filter --type nope a.txt; echo $status
path extension . .. .config .config. a.b/c ../banana x.tar.gz; echo $status
path change-extension wmv . a.txt .config; echo $status
path change-extension; echo $status
path basename -E a.txt .foo /b/c.d/ / ''; echo $status
path basename a.txt; echo $status
path dirname // /a a a/b//c/; echo $status
path normalize -- -x ./-y a/../.. /../b; echo $status
path sort b10 b2 a/1 a-1 aZ a1 B2; echo $status
path sort --unique --key=basename x/a y/a x/b; echo $status
path sort -r --key dirname b/1 a/2 b/0; echo $status
path sort --key=size a; echo $status
path resolve link gone/../x /nope/./y | string replace -- (pwd -P) PWD; echo $status
path mtime gone; echo $status
path basename -q a; echo $status
printf 'a/b\0c/d\0' | path basename; echo $status
builtin realpath link gone / /nope /../../x /abc/// | string replace -- (pwd -P) PWD
builtin realpath /no/such/dir; echo $status
builtin realpath -s link | string replace -- (pwd -P) PWD
cd ..
rm -r d
