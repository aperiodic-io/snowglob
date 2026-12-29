#define _GNU_SOURCE
#include <sched.h>
#include <unistd.h>
#include <stdlib.h>
int main(int n,char**a){cpu_set_t s;CPU_ZERO(&s);CPU_SET(atoi(a[1]),&s);sched_setaffinity(0,sizeof s,&s);execvp(a[2],a+2);return 1;}
