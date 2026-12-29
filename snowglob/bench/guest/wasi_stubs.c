int system(const char*c){(void)c;return -1;}
int gethostname(char*b,unsigned long n){if(n)b[0]=0;return 0;}
