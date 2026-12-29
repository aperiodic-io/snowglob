# Where mote differs from Linux in gVisor's system call tests

Made by `arch/conformance/gvsort.py`; do not edit. The cases are in `arch/conformance/results/gvisor-cases.tsv`.
Of the cases that pass natively, 2590 do not pass on mote.

| Class | Cases |
|---|---|
| not offered | 1051 |
| said | 943 |
| other errno | 74 |
| SILENT | 148 |
| hang | 6 |
| not reached | 366 |
| unsorted | 2 |

## Not offered

| What mote does not have | Cases |
|---|---|
| landlock | 470 |
| netfilter | 278 |
| raw sockets | 99 |
| packet sockets | 68 |
| cgroup controllers | 43 |
| cgroup eBPF | 37 |
| kernel keyrings | 32 |
| io_uring | 24 |

## Gaps that the program learns of

| Program | What | Cases |
|---|---|---|
| mount | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SYS_ADMIN)) | 113 |
| overlay | ENODEV | 61 |
| socket_ipv4_datagram_based_socket_unbound_loopback | skips: !ASSERT_NO_ERRNO_AND_VALUE( HaveRawIPSocketCapability(GetParam().domain, GetParam().protocol)) | 60 |
| mount_fd | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SYS_ADMIN)) | 56 |
| socket_unix_dgram_local | skips: SO_SNDBUF = 425984, want 4198400 | 48 |
| posix_acl | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SYS_ADMIN)) | 46 |
| openat2 | ENOSYS | 43 |
| socket_unix_seqpacket_local | skips: SO_SNDBUF = 425984, want 4198400 | 24 |
| posix_acl | ENODEV | 23 |
| uidgid | skips: !ASSERT_NO_ERRNO_AND_VALUE(IsRoot()) | 21 |
| exec_binary | EACCES | 20 |
| mq | ENOSYS | 19 |
| aio | ENOSYS | 18 |
| proc_net | ENOENT | 18 |
| stat | skips: !IsRunningOnGvisor() && !StatxSupportsMountRoot() | 16 |
| wait | EINVAL | 15 |
| posix_acl | ENOTSUP | 14 |
| proc | ENOENT | 14 |
| socket_abstract | ENOTTY | 12 |
| socket_filesystem | ENOTTY | 12 |
| socket_unix_pair | ENOTTY | 12 |
| socket_unix_stream | EAGAIN | 12 |
| fcntl | EINVAL | 11 |
| process_vm_read_write | ENOSYS | 11 |
| chown | EACCES | 10 |
| capabilities | EPERM | 8 |
| mempolicy | ENOSYS | 8 |
| socket_stress | EROFS | 8 |
| bridge | EACCES | 7 |
| futex | EFAULT | 7 |
| ioctl | ENOTTY | 7 |
| chown | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability((CAP_SETUID))) | 6 |
| chown | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETUID)) | 6 |
| overlay | skips: !IsRunningOnGvisor() && ret < 0 && errno == EOPNOTSUPP | 6 |
| proc | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETUID)) | 6 |
| sched | ENOSYS | 6 |
| socket_unix_unbound_abstract | EACCES | 6 |
| posix_acl | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETUID)) | 5 |
| proc_pid_smaps | EINVAL | 5 |
| setns | EACCES | 5 |
| socket_netdevice | EACCES | 5 |
| exec_binary | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETUID)) | 4 |
| msgqueue | skips: !MsgCopySupported() | 4 |
| network_namespace | EINVAL | 4 |
| pivot_root | ENOENT | 4 |
| ptrace | EPERM | 4 |
| socket_ipv4_udp_unbound_loopback | EADDRNOTAVAIL | 4 |
| socket_ipv4_udp_unbound_loopback | EAGAIN | 4 |
| socket_ipv4_udp_unbound_loopback_netlink | ENOTSUP | 4 |
| socket_ipv4_udp_unbound_loopback_nogotsan | EROFS | 4 |
| fork | ENOSYS | 3 |
| mremap | EINVAL | 3 |
| pty | ENOTTY | 3 |
| pty | ETIMEDOUT | 3 |
| rename | EINVAL | 3 |
| tcp_socket | ENOPROTOOPT | 3 |
| time | skips: !ASSERT_NO_ERRNO_AND_VALUE(IsVsyscallEnabled()) | 3 |
| exec | EACCES | 2 |
| exec_binary | ENOENT | 2 |
| flock | EINVAL | 2 |
| getdents | EFAULT | 2 |
| inotify | EPERM | 2 |
| membarrier | skips: (ASSERT_NO_ERRNO_AND_VALUE(SupportedMembarrierCommands()) & kRequiredCommands) != kRequiredCommands | 2 |
| mount_fd | ENOSYS | 2 |
| mremap | EFAULT | 2 |
| network_namespace | EACCES | 2 |
| posix_acl | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_FSETID)) | 2 |
| proc | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_FOWNER)) | 2 |
| proc | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SYS_ADMIN)) | 2 |
| proc_net | EROFS | 2 |
| shm | EINVAL | 2 |
| socket_inet_loopback_nogotsan | EROFS | 2 |
| stat | skips: ASSERT_NO_ERRNO_AND_VALUE(IsOverlayfs(GetAbsoluteTestTmpdir())) | 2 |
| sysret | EPERM | 2 |
| udp_socket | ENOTTY | 2 |
| wait | ECHILD | 2 |
| access | EINVAL | 1 |
| chown | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETFCAP)) | 1 |
| chown | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETGID)) | 1 |
| clock_nanosleep | ENOTSUP | 1 |
| close_range | EINVAL | 1 |
| dev | ESPIPE | 1 |
| epoll | ELOOP | 1 |
| exec | skips: !ASSERT_NO_ERRNO_AND_VALUE(HaveCapability(CAP_SETUID)) | 1 |
| exec_binary | skips: no reason given | 1 |
| inotify | ENOTSUP | 1 |
| inotify | skips: no reason given | 1 |
| link | skips: no reason given | 1 |
| link | skips: protected_hardlinks is disabled | 1 |
| lseek | EINVAL | 1 |
| membarrier | skips: (ASSERT_NO_ERRNO_AND_VALUE(SupportedMembarrierCommands()) & MEMBARRIER_CMD_GLOBAL) == 0 | 1 |
| memfd | skips: !ASSERT_NO_ERRNO_AND_VALUE(IsTmpfs(tmpdir.c_str())) | 1 |
| mount | EPERM | 1 |
| msgqueue | EACCES | 1 |
| msgqueue | skips: no reason given | 1 |
| overlay | skips: WIFEXITED(status) && WEXITSTATUS(status) == kOverlayUnsupported | 1 |
| overlay | skips: no reason given | 1 |
| prctl_setuid | skips: !IsRunningOnGvisor() | 1 |
| pread64 | EFBIG | 1 |
| proc | EINVAL | 1 |
| proc_net | EINVAL | 1 |
| process_vm_read_write | EFAULT | 1 |
| rename | skips: ASSERT_NO_ERRNO_AND_VALUE(IsOverlayfs(GetAbsoluteTestTmpdir())) | 1 |
| shm | skips: no reason given | 1 |
| socket_netdevice | skips: no reason given | 1 |
| socket_netlink_route | EACCES | 1 |
| socket_netlink_route | ENOTSUP | 1 |
| socket_netlink_uevent | ENOPROTOOPT | 1 |
| syslog | EPERM | 1 |
| truncate | EPERM | 1 |
| udp_socket | ENOPROTOOPT | 1 |
| uname | EINVAL | 1 |
| uname | ENOSYS | 1 |
| unlink | ENOENT | 1 |

## Refused with another errno

| Program | What | Cases |
|---|---|---|
| posix_acl | ENOTSUP for EINVAL | 6 |
| getdents | ENOTDIR for EBADF | 4 |
| fcntl | EINVAL for ESRCH | 3 |
| fork | ENOSYS for EINVAL | 3 |
| mempolicy | ENOSYS for EINVAL | 3 |
| openat2 | ENOSYS for E2BIG | 2 |
| posix_acl | ENOTSUP for ENOTSUP | 2 |
| proc | EACCES for EPERM | 2 |
| proc | EPERM for ENOENT | 2 |
| process_vm_read_write | ENOSYS for EFAULT | 2 |
| process_vm_read_write | ENOSYS for EINVAL | 2 |
| process_vm_read_write | ENOSYS for ESRCH | 2 |
| sched | ENOSYS for EINVAL | 2 |
| socket_ip_unbound_netlink | ENOTSUP for ENETUNREACH | 2 |
| socket_netlink | EAFNOSUPPORT for ESOCKTNOSUPPORT | 2 |
| tcp_socket | EBADF for EAGAIN | 2 |
| udp_socket | ENOTTY for ENOENT | 2 |
| chmod | EBADF for ENOENT | 1 |
| clock_nanosleep | EINVAL for EFAULT | 1 |
| copy_file_range | EINVAL for EISDIR | 1 |
| copy_file_range | EINVAL for EOVERFLOW | 1 |
| fcntl | EINVAL for EBADF | 1 |
| flock | EINVAL for EAGAIN | 1 |
| inotify | EBADF for ESPIPE | 1 |
| lseek | EINVAL for EBADF | 1 |
| mount_fd | ENOSYS for EINVAL | 1 |
| mount_fd | ENOSYS for EPERM | 1 |
| openat2 | ENOSYS for EFAULT | 1 |
| openat2 | ENOSYS for EINVAL | 1 |
| overlay | ENODEV for EINVAL | 1 |
| posix_acl | ENOTSUP for EACCES | 1 |
| prctl | EINVAL for EPERM | 1 |
| pread64 | ESPIPE for EBADF | 1 |
| preadv | ESPIPE for EBADF | 1 |
| preadv2 | ESPIPE for EBADF | 1 |
| proc | EACCES for ENOTDIR | 1 |
| proc | ENOENT for ESRCH | 1 |
| proc | ENOTDIR for ENOENT | 1 |
| proc | EPERM for EACCES | 1 |
| proc | EPERM for EEXIST | 1 |
| ptrace | EPERM for EINVAL | 1 |
| sched | ENOSYS for E2BIG | 1 |
| sched | ENOSYS for ESRCH | 1 |
| socket_netdevice | ENODEV for EPERM | 1 |
| splice | EFBIG for EINVAL | 1 |
| truncate | EINVAL for EBADF | 1 |
| truncate | EPERM for EINVAL | 1 |
| uname | ENOSYS for EPERM | 1 |
