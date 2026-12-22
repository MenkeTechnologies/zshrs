# math's scale, scale mode, base and out-of-range results.
math 'sqrt(-0)'; math -0.0000001; math -s0 -0.5; math 1e15/3; math 1/3; math 1500; math 0
math -m floor -1.5; math -s 2 -m ceil 1.234; math -s0 -m round 2.5; math --scale-mode=trunc -s1 -- -1.29
math --scale=max 1/3; math -s 3 1/8; math -s3 2/3
math -b 8 -9; math -b hex -s 0 -255.5; math -boctal 0; math --base 16 255
for bad in '2^999999' 'sqrt(-1)' '2^53 + 1'
    math $bad
    echo $status
end
math -s 16 1; echo $status
math -m up 1; echo $status
math -b 7 1; echo $status
math -b 16 -s 3 1; echo $status
math -1 x 3; math -x; echo $status
