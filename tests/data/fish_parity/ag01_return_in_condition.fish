function a; while return 5; echo b; end; echo no; end; a; echo A $status
function b; while false; or return 5; end; echo no; end; b; echo B $status
function c; false; while true; and return 5; end; end; c; echo C $status
function d; while test (count $argv) -lt 3; or return 7; set -a argv x; end; end; d; echo D $status
function e; if return 6; end; echo no; end; e; echo E $status
function f; for i in 1 2; while return 4; end; echo no; end; echo no2; end; f; echo F $status
function g; while begin; return 3; end; end; end; g; echo G $status
function h; while true; return 8; end; end; h; echo H $status
function i; while true; false; while return 2; end; end; end; i; echo I $status
function j; while not return 5; end; end; j; echo J $status
function k; while return; end; end; false; k; echo K $status
