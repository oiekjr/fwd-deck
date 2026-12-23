#include <arpa/inet.h>
#include <libproc.h>
#include <stdbool.h>
#include <sys/select.h>

// libproc の非公開APIが利用できない OS でも従来の lsof に戻せるようにする。
extern __typeof__(proc_pidinfo) proc_pidinfo __attribute__((weak_import));
extern __typeof__(proc_pidfdinfo) proc_pidfdinfo __attribute__((weak_import));

extern __typeof__(proc_pidpath) proc_pidpath __attribute__((weak_import));

// 起動時と停止直前だけ OS の起動時刻と実行ファイルを取得する。
bool fwd_deck_process_identity(int pid, uint64_t *seconds, uint64_t *micros,
                               char *path, uint32_t capacity) {
    if (!proc_pidinfo || !proc_pidpath || proc_pidpath(pid, path, capacity) <= 0) {
        return false;
    }

    struct proc_bsdinfo info;
    int size = proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info));
    if (size != sizeof(info) || info.pbi_pid != (uint32_t)pid) {
        return false;
    }

    *seconds = info.pbi_start_tvsec;
    *micros = info.pbi_start_tvusec;
    return true;
}

// ファイル記述子の走査を FD_SETSIZE 件に抑え、待ち受けを確認できた場合だけ真を返す。
bool fwd_deck_has_listener(int pid, uint16_t port) {
    if (!proc_pidinfo || !proc_pidfdinfo) {
        return false;
    }

    struct proc_fdinfo fds[FD_SETSIZE];
    int bytes = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, fds, sizeof(fds));
    if (bytes <= 0 || (size_t)bytes > sizeof(fds) || bytes % sizeof(fds[0]) != 0) {
        return false;
    }

    for (size_t i = 0; i < bytes / sizeof(fds[0]); i++) {
        if (fds[i].proc_fdtype != PROX_FDTYPE_SOCKET) {
            continue;
        }

        struct socket_fdinfo info;
        int size = proc_pidfdinfo(pid, fds[i].proc_fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info));
        if (size != sizeof(info) || info.psi.soi_kind != SOCKINFO_TCP) {
            continue;
        }

        const struct tcp_sockinfo *tcp = &info.psi.soi_proto.pri_tcp;
        if (tcp->tcpsi_state == TSI_S_LISTEN && ntohs(tcp->tcpsi_ini.insi_lport) == port) {
            return true;
        }
    }
    return false;
}
