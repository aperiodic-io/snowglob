// Writing to a set-user-ID / set-group-ID file clears those bits, unless the writer is the real
// machine root (CAP_FSETID in the first user namespace). A world-writable set-uid-root program must
// not survive a write by an unprivileged user, or that user becomes root by running it.
#include "own.h"
#include <sys/wait.h>
#include <sys/sendfile.h>
#include <sched.h>
#include <grp.h>
static int wr(const char*p,const char*s){int f=open(p,O_WRONLY);if(f<0)return -1;int n=write(f,s,strlen(s));close(f);return n;}
static int mode_of(const char*f){struct stat s;return stat(f,&s)?-1:(s.st_mode&07777);}
static void mk(const char*f){int d=open(f,O_CREAT|O_TRUNC|O_RDWR,0777);if(write(d,"0123456789",10)<0)_exit(3);close(d);chmod(f,06777);}
// do one write in a child with the given identity; return the file's mode after
static int after(const char*f,int how,int uid,const char*nsmap){
    mk(f);
    int p=fork();
    if(!p){
        if(nsmap){if(unshare(CLONE_NEWUSER)){_exit(4);}wr("/proc/self/uid_map",nsmap);wr("/proc/self/setgroups","deny");wr("/proc/self/gid_map",nsmap);}
        else if(uid){setgroups(0,0);if(syscall(SYS_setresgid,uid,uid,uid)||syscall(SYS_setresuid,uid,uid,uid))_exit(4);}
        int d=open(f,O_RDWR),i=open("src",O_RDONLY);loff_t o=0;
        switch(how){
            case 0: if(write(d,"x",1)<0){} break;
            case 1: if(ftruncate(d,4)<0){} break;
            case 2: if(truncate(f,6)<0){} break;
            case 3: if(fallocate(d,0,0,40)<0){} break;          // grow
            case 4: if(fallocate(d,1,80,8)<0){} break;          // KEEP_SIZE
            case 5: if(fallocate(d,3,0,2)<0){} break;           // PUNCH_HOLE|KEEP_SIZE
            case 6: if(fallocate(d,0x10,0,4)<0){} break;        // ZERO_RANGE
            case 7: if(pwrite(d,"y",1,2)<0){} break;
            case 8: if(sendfile(d,i,0,2)<0){} break;
            case 9: {int q[2];if(pipe(q)){}if(write(q[1],"zz",2)<0){} if(splice(q[0],0,d,&o,2,0)<0){}} break;
        }
        _exit(0);
    }
    reap(p);
    return mode_of(f);
}
static const char*NM[]={"write","ftruncate","truncate","fallocate grow","fallocate keep_size","fallocate punch","fallocate zero","pwrite","sendfile","splice"};
int main(){
    SYS(mkdir("t",0777)); SYS(chdir("t"));
    { int d=open("src",O_CREAT|O_RDWR,0644); if(write(d,"source",6)<0){} close(d); }
    for(int how=0;how<10;how++){
        int um=after("f",how,1000,0);         // unprivileged uid 1000
        CHECK((um&06000)==0,"uid 1000 by %s leaves %o",NM[how],um);
        int nm=after("f",how,0,"0 0 1");       // root of its own user namespace (identity map)
        CHECK((nm&06000)==0,"ns root by %s leaves %o",NM[how],nm);
        int rm=after("f",how,0,0);             // the machine root keeps the bits
        CHECK((rm&06000)==06000,"machine root by %s leaves %o",NM[how],rm);
    }
    // Set-gid on write: the set-user-ID bit always goes; the set-group-ID bit goes too, unless the writer is in the
    // file's group and the file has no group-execute bit. (Mandatory record locking, which gave set-gid-without-x a
    // meaning, left Linux in 5.15; now it is cleared like any set-id bit.) Writer here is uid/gid 1000, no groups.
    struct { int mode, fgid, want; } sg[] = {
        {02766, 0, 00766},    // not in the group, no group-x: cleared
        {02606, 0, 00606},    // not in the group, no group-x: cleared
        {06766, 0, 00766},    // set-uid+set-gid, not in the group: both cleared
        {02766, 1000, 02766}, // in the group, no group-x: kept
        {06766, 1000, 02766}, // in the group, no group-x: set-uid cleared, set-gid kept
        {02076, 1000, 00076}, // in the group, group-x present: cleared
        {02777, 0, 00777},    // group-x present: cleared
    };
    for (int i = 0; i < 7; i++) {
        int d = open("sgf", O_CREAT | O_TRUNC | O_RDWR, 0777); if (write(d, "ab", 2) < 0) {} close(d);
        if (chown("sgf", 0, sg[i].fgid) || chmod("sgf", sg[i].mode)) { CHECK(0, "setup sgf %o", sg[i].mode); continue; }
        int p = fork();
        if (!p) { setgroups(0, 0); if (syscall(SYS_setresgid, 1000, 1000, 1000) || syscall(SYS_setresuid, 1000, 1000, 1000)) _exit(3);
            int f = open("sgf", O_RDWR); if (f >= 0) { if (write(f, "Z", 1) < 0) {} close(f); } _exit(f < 0 ? 4 : 0); }
        int st = reap(p);
        CHECK(mode_of("sgf") == sg[i].want, "mode %o fgid %d -> %o want %o (write %s)", sg[i].mode, sg[i].fgid, mode_of("sgf"), sg[i].want, st ? "denied" : "ok");
    }
    if(chdir("..")){} if(system("rm -r t")){}
    DONE();
}
