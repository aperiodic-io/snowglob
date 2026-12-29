// Set PR_SPEC_INDIRECT_BRANCH + STORE_BYPASS force-disable (inherited across execve), then exec argv[2..].
#define _GNU_SOURCE
#include <sys/prctl.h>
#include <unistd.h>
#include <stdlib.h>
#include <stdio.h>
#ifndef PR_SET_SPECULATION_CTRL
#define PR_SET_SPECULATION_CTRL 53
#define PR_SPEC_STORE_BYPASS 0
#define PR_SPEC_INDIRECT_BRANCH 1
#define PR_SPEC_FORCE_DISABLE 8
#endif
int main(int c,char**v){
  if(atoi(v[1])){ prctl(PR_SET_SPECULATION_CTRL,PR_SPEC_INDIRECT_BRANCH,PR_SPEC_FORCE_DISABLE,0,0);
                  prctl(PR_SET_SPECULATION_CTRL,PR_SPEC_STORE_BYPASS,PR_SPEC_FORCE_DISABLE,0,0); }
  execvp(v[2],v+2); perror("exec"); return 127;
}
