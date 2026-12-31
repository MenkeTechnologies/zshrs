function a; if return 6; end; echo no; end; a; echo A $status
function b; if false; else if return 6; end; echo no; end; b; echo B $status
function c; begin; if return 6; end; end; echo no; end; c; echo C $status
function d; false; if return 6; end; end; d; echo D $status
function f; if false; or return 6; end; end; f; echo F $status
function g; if begin; true; return 6; end; end; end; g; echo G $status
function h; for x in 1; if return 6; end; end; end; h; echo H $status
function i; false; and return 6; or return 7; end; i; echo I $status
function j; not return 6; end; j; echo J $status
function k; if true; return 6; end; end; k; echo K $status
function l; while true; if return 6; end; end; end; l; echo L $status
function m; switch a; case a; if return 6; end; end; end; m; echo M $status
for x in 1 2; if break; end; echo no; end; echo O $status
for x in 1 2; if false; or continue; end; echo no; end; echo P $status
while true; if begin; false; break; end; end; end; echo Q $status
function r; set -l i 0; while test $i -lt 2; or return 9; set i (math $i + 1); false; end; end; r; echo R $status
function s; false; while true; true; and return (count a b); end; end; s; echo S $status
function t; if return 6 7; end; echo t; end; t; echo T $status
function u; if return x; end; echo u $status; end; u; echo U $status
function v; if test (return 3; echo a) = a; end; echo v $status; end; v
function x1; false; or if return 3; end; end; x1; echo X $status
