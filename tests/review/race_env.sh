#!/bin/sh
# Builds a published root at $1 with: channel symlink generic/r/c -> ../../.generations/... (file a.txt = "inside"),
# an in-tree directory generic/swap (a.txt = "inside") that a mutator swaps with a symlink to $1/../outside (a.txt = "SECRET").
set -eu
P=$1/pub; O=$1/outside
mkdir -p $P/.generations/generic/r/c/g1/files $P/generic/r $O $P/generic/swapdir
echo inside > $P/.generations/generic/r/c/g1/files/a.txt; echo inside > $P/generic/swapdir/a.txt; echo SECRET > $O/a.txt
ln -s ../../.generations/generic/r/c/g1 $P/generic/r/c
ln -s ../../outside $P/generic/swaplink
