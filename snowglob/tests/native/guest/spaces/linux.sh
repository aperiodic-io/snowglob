#!/bin/sh
# nat.sh ROOT SECONDS CMD...: as user 1000 with ROOT as /, on this Linux, in own mounts, processes and network with loopback.
R=$(realpath "$1"); T=$2; shift 2
exec setsid timeout -k 1 "$T" unshare -m -n -p -f --kill-child sh -c 'R=$0; mount --make-rprivate /; mount --rbind "$R" "$R"; mount -t proc p "$R/proc"; mount --rbind /dev "$R/dev"; mkdir -p "$R/old"; exec python3 -I -c "
import os,sys,ctypes,socket,fcntl,struct
fcntl.ioctl(socket.socket(),0x8914,struct.pack(\"16sH14x\",b\"lo\",0x49))
l=ctypes.CDLL(None,use_errno=True)
os.chdir(sys.argv[1]); assert l.syscall(155,b\".\",b\"old\")==0; os.chdir(\"/\"); assert l.umount2(b\"/old\",2)==0
os.setgroups([]); os.setresgid(1000,1000,1000); os.setresuid(1000,1000,1000); os.execve(sys.argv[2],sys.argv[2:],{\"PATH\":\"/bin\",\"HOME\":\"/tmp\",**{k:os.environ[k] for k in (\"F\",\"N\",\"HOSTILE_NS\") if k in os.environ}})
" "$R" "$@"' "$R" "$@"
