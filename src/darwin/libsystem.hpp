// Clean-room libSystem.B.dylib / libc / libdispatch / Mach / POSIX ABI shim
// translating Darwin syscall flags, errno values, and struct layouts onto Linux.

#ifndef FINN_DARWIN_LIBSYSTEM_HPP
#define FINN_DARWIN_LIBSYSTEM_HPP

#include <cstddef>
#include <cstdint>
#include <string>
#include <unordered_map>

namespace finn::darwin {

// Compatibility version exposed to guest programs by libSystem,
// Foundation and Swift. The host kernel version is unrelated.
struct DarwinOSVersion {
    std::int64_t major, minor, patch;
    std::string short_name() const {
        return std::to_string(major) + "." + std::to_string(minor) +
               (patch ? "." + std::to_string(patch) : "");
    }
};
inline constexpr DarwinOSVersion kDarwinOSVersion{14, 0, 0};

// Darwin 64-bit struct stat64 (144 bytes, used by _stat$INODE64 / arm64 _stat).
struct DarwinStat64 {
    std::int32_t st_dev;
    std::uint16_t st_mode;
    std::uint16_t st_nlink;
    std::uint64_t st_ino;
    std::uint32_t st_uid;
    std::uint32_t st_gid;
    std::int32_t st_rdev;
    std::int32_t pad0;
    std::int64_t st_atime_sec;
    std::int64_t st_atime_nsec;
    std::int64_t st_mtime_sec;
    std::int64_t st_mtime_nsec;
    std::int64_t st_ctime_sec;
    std::int64_t st_ctime_nsec;
    std::int64_t st_birthtime_sec;
    std::int64_t st_birthtime_nsec;
    std::int64_t st_size;
    std::int64_t st_blocks;
    std::int32_t st_blksize;
    std::uint32_t st_flags;
    std::uint32_t st_gen;
    std::int32_t st_lspare;
    std::int64_t st_qspare[2];
};

// Darwin 64-bit struct dirent (1048 bytes, used by _readdir$INODE64 / arm64 _readdir).
struct DarwinDirent64 {
    std::uint64_t d_ino;
    std::uint64_t d_seekoff;
    std::uint16_t d_reclen;
    std::uint16_t d_namlen;
    std::uint8_t d_type;
    char d_name[1024];
};

// Legacy 64-bit FTSENT uses 16-bit lengths and node types. The name
// trails the fixed header and must remain readable until the next read.
struct DarwinFtsEntry {
    DarwinFtsEntry *cycle, *parent, *link;
    std::int64_t number;
    void* pointer;
    char *access_path, *path;
    std::int32_t error, symfd;
    std::uint16_t path_length, name_length;
    std::uint64_t inode;
    std::int32_t device;
    std::uint16_t links;
    std::int16_t level;
    std::uint16_t info, flags, instruction;
    DarwinStat64* status;
    char name[1024];
};
static_assert(offsetof(DarwinFtsEntry, name) == 104);
static_assert(sizeof(DarwinStat64) == 144);

struct DarwinStatfs {
    std::uint32_t block_size;
    std::int32_t io_size;
    std::uint64_t blocks, free_blocks, available_blocks, files, free_files;
    std::int32_t fsid[2];
    std::uint32_t owner, type, flags, subtype;
    char type_name[16], mounted_on[1024], mounted_from[1024];
    std::uint32_t extended_flags, reserved[7];
};
static_assert(sizeof(DarwinStatfs) == 2168);

// Sets argc/argv/executable path exposed via _NSGetArgc / _NSGetArgv / _NSGetExecutablePath.
void set_darwin_process_args(int argc, char** argv, const std::string& executable_path);

// Populates the loader symbol table with libSystem.B.dylib, libc, libm, and libdispatch symbols.
void register_libsystem_symbols(std::unordered_map<std::string, void*>* table);

}  // namespace finn::darwin

#endif
