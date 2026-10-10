#include <stdlib.h>
unsigned long f(unsigned long x){return _byteswap_ulong(x);}
void g(char*d,const char*s){for(int i=0;i<64;i++)d[i]=s[i];}
