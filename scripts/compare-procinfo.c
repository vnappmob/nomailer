// Prints one line per process for scripts/compare-apps.mjs (D107):
//   <pid>\t<responsible pid>\t<physical footprint, bytes>\t<processor time, ns>\t<name>\t<executable path>
// The executable path tells the app's own processes (inside its bundle, or WebKit's
// services) from shared system services macOS also holds the app responsible for.
// The responsible pid is how macOS attributes helper processes, such as WebKit's
// WebContent and Networking services, to the app that asked for them (Activity
// Monitor groups by it). It is read through
// `responsibility_get_pid_responsible_for_pid`, an undocumented libSystem function,
// looked up at run time; without it the responsible pid is printed as -1.
// The footprint and processor time are the kernel's own counters
// (`proc_pid_rusage`, RUSAGE_INFO_V4), the same `phys_footprint` that `footprint`
// reports. The processor time is counted in Mach time units on Apple silicon and
// converted to nanoseconds with the timebase. Processes the caller may not inspect are printed with zeros.
// macOS only. Build: cc -O -o <out> scripts/compare-procinfo.c
#include <dlfcn.h>
#include <libproc.h>
#include <mach/mach_time.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>

int main(void) {
    pid_t (*responsible)(pid_t) =
        (pid_t(*)(pid_t))dlsym(RTLD_DEFAULT, "responsibility_get_pid_responsible_for_pid");
    mach_timebase_info_data_t timebase;
    if (mach_timebase_info(&timebase) != KERN_SUCCESS || timebase.denom == 0) return 1;
    int count = proc_listallpids(NULL, 0);
    if (count <= 0) return 1;
    size_t cap = (size_t)count + 256;
    pid_t *pids = calloc(cap, sizeof(pid_t));
    if (!pids) return 1;
    count = proc_listallpids(pids, (int)(cap * sizeof(pid_t)));
    for (int i = 0; i < count; i++) {
        pid_t pid = pids[i];
        if (pid <= 0) continue;
        pid_t owner = responsible ? responsible(pid) : -1;
        struct rusage_info_v4 info;
        uint64_t footprint = 0, cpu = 0;
        if (proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&info) == 0) {
            footprint = info.ri_phys_footprint;
            cpu = (info.ri_user_time + info.ri_system_time) * timebase.numer / timebase.denom;
        }
        char name[2 * MAXCOMLEN + 1] = "";
        proc_name(pid, name, sizeof(name));
        char exe[PROC_PIDPATHINFO_MAXSIZE] = "";
        if (proc_pidpath(pid, exe, sizeof(exe)) <= 0) exe[0] = '\0';
        printf("%d\t%d\t%llu\t%llu\t%s\t%s\n", pid, owner, (unsigned long long)footprint,
               (unsigned long long)cpu, name, exe);
    }
    free(pids);
    return 0;
}
