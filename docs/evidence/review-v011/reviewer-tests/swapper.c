/* Reviewer test helper: swap generic/swapdir and generic/swaplink by rename(2) in a tight loop. */
#include <stdio.h>
int main(int c, char **v) { (void)c; char a[512], b[512], t[512];
  snprintf(a, sizeof a, "%s/swapdir", v[1]); snprintf(b, sizeof b, "%s/swaplink", v[1]); snprintf(t, sizeof t, "%s/swaptmp", v[1]);
  for (;;) { rename(a, t); rename(b, a); rename(t, b); } }
