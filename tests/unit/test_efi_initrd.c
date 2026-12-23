/* Exercise the same freestanding code used in the AA64 and x64 EFI images. */
#include <assert.h>
#include <stdlib.h>
#include <string.h>

#define memcpy efi_memcpy
#define memset efi_memset
#include "../../src/boot/efi_main.c"
#undef memset
#undef memcpy

enum { MIB = 1024 * 1024 };
static UINTN file_size, position, largest_allocation, read_calls;
static int short_eof, open_files, live_buffers, install_calls;

static EFI_STATUS EFIAPI open_file(EFI_FILE_PROTOCOL *root, EFI_FILE_PROTOCOL **out,
                                   const CHAR16 *path, UINT64 mode, UINT64 attr) {
    assert(mode == EFI_FILE_MODE_READ && attr == 0 && path[0] == '\\');
    if (path[1] == 'x') return EFI_NOT_FOUND;
    *out = root;
    position = 0;
    ++open_files;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI file_info(EFI_FILE_PROTOCOL *file, const EFI_GUID *type,
                                   UINTN *length, void *buffer) {
    assert(file && type == &gEfiFileInfoGuid && *length >= sizeof(EFI_FILE_INFO));
    ((EFI_FILE_INFO *)buffer)->FileSize = file_size;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI read_data(EFI_FILE_PROTOCOL *file, UINTN *length, void *buffer) {
    assert(file && *length <= 8 * MIB && *length <= file_size - position);
    ++read_calls;
    if (short_eof && position) *length = 0;
    else if (*length > MIB) *length = MIB;
    memset(buffer, (int)(position / MIB + 1), *length);
    position += *length;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI close_file(EFI_FILE_PROTOCOL *file) {
    assert(file && open_files == 1);
    --open_files;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI allocate(UINT32 type, UINTN length, void **out) {
    assert(type == EFI_LOADER_DATA);
    if (length > largest_allocation) largest_allocation = length;
    if (length > 10 * MIB) return EFI_LOAD_ERROR;
    *out = malloc(length);
    assert(*out);
    ++live_buffers;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI release(void *ptr) {
    assert(ptr && live_buffers > 0);
    free(ptr);
    --live_buffers;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI fail_install(EFI_HANDLE *handle, ...) {
    assert(handle && !*handle);
    ++install_calls;
    return EFI_LOAD_ERROR;
}

static void test_firmware_identity(void) {
    assert(efi_main(NULL, NULL) == EFI_INVALID_PARAMETER);
    EFI_SYSTEM_TABLE empty = {0};
    assert(efi_main(NULL, &empty) == EFI_INVALID_PARAMETER);
    char type[20];
    firmware_type((2u << 16) | 80, type);
    assert(!strcmp(type, "UEFI 2.8"));
    firmware_type((2u << 16) | 100, type);
    assert(!strcmp(type, "UEFI 2.10"));
    firmware_type((2u << 16) | 101, type);
    assert(!strcmp(type, "UEFI 2.10.1"));
    firmware_type(UINT32_MAX, type);
    assert(!strcmp(type, "UEFI 65535.6553.5"));

    /* An odd-sized hardware prefix and split file path from a chain loader. */
    uint8_t path[] = {
        1, 1, 5, 0, 3,
        4, 4, 16, 0, '\\',0,'E',0,'F',0,'I',0,'\\',0,0,0,
        4, 4, 16, 0, '\\',0,'F',0,'i',0,'n',0,'n',0,0,0,
        4, 4, 16, 0, 'x',0,'.',0,'e',0,'f',0,'i',0,0,0,
        0x7f, 0xff, 4, 0
    };
    const EFI_DEVICE_PATH_PROTOCOL *dp = (const EFI_DEVICE_PATH_PROTOCOL *)path;
    CHAR16 buf[16];
    assert(image_file_path(dp, buf, 16));
    assert(!memcmp(buf, L"\\EFI\\Finn\\x.efi", sizeof(buf)));
    assert(!image_file_path(dp, buf, 15));
    assert(!image_file_path(NULL, buf, 16));
    path[19] = 'x';
    assert(!image_file_path(dp, buf, 16));
    path[7] = 15;
    assert(!image_file_path(dp, buf, 16));
    path[2] = 0;
    assert(!image_file_path(dp, buf, 16));
}

static struct {
    const CHAR16 *name;
    const CHAR16 *value;
} preferences[] = {
    {L"LoaderConfigTimeout", L"15"},
    {L"LoaderConfigTimeoutOneShot", L"0"},
    {L"LoaderEntryDefault", L"second.conf"},
    {L"LoaderEntryOneShot", L"third.conf"}
};
static int deny_delete;
static UINTN short_variable;

static int find_setting(const CHAR16 *name) {
    for (int i = 0; i < 4; ++i) {
        if (u16_len(name) == u16_len(preferences[i].name) &&
            !memcmp(name, preferences[i].name, u16_len(name) * sizeof(CHAR16))) return i;
    }
    return -1;
}

static EFI_STATUS EFIAPI read_setting(const CHAR16 *name, const EFI_GUID *guid,
                                      UINT32 *attrs, UINTN *size, void *buf) {
    assert(guid == &gSystemdLoaderGuid);
    int i = find_setting(name);
    if (i < 0 || !preferences[i].value) return EFI_NOT_FOUND;
    UINTN bytes = (u16_len(preferences[i].value) + 1) * sizeof(CHAR16);
    if (short_variable && i == 3) bytes -= short_variable;
    assert(bytes <= *size);
    *attrs = 7;
    *size = bytes;
    memcpy(buf, preferences[i].value, bytes);
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI remove_setting(const CHAR16 *name, const EFI_GUID *guid,
                                        UINT32 attrs, UINTN size, const void *buf) {
    assert(guid == &gSystemdLoaderGuid && attrs == 7 && !size && !buf);
    int i = find_setting(name);
    assert(i == 1 || i == 3);
    if (deny_delete) return EFI_LOAD_ERROR;
    preferences[i].value = NULL;
    return EFI_SUCCESS;
}

static void test_boot_preferences(void) {
    EFI_RUNTIME_SERVICES runtime = {.GetVariable = read_setting, .SetVariable = remove_setting};
    gRT = &runtime;
    BootEntry entries[] = {{.id = "first.conf"}, {.id = "second.conf"}, {.id = "third.conf"}};
    BootLoaderConfig cfg = {.timeout_sec = 3, .default_pattern = "f*.conf"};
    assert(boot_selection(&cfg, entries, 3) == 2 && cfg.timeout_sec == -1);
    assert(!preferences[1].value && !preferences[3].value);
    assert(boot_selection(&cfg, entries, 3) == 1 && cfg.timeout_sec == 15);
    preferences[1].value = L"4";
    preferences[3].value = L"first.conf";
    deny_delete = 1;
    assert(boot_selection(&cfg, entries, 3) == 1 && cfg.timeout_sec == 15);
    deny_delete = 0;
    assert(boot_selection(&cfg, entries, 3) == 0 && cfg.timeout_sec == 4);
    for (short_variable = 1; short_variable <= 2; ++short_variable) {
        preferences[3].value = L"third.conf";
        assert(boot_selection(&cfg, entries, 3) == 1 && !preferences[3].value);
    }
    short_variable = 0;
    preferences[3].value = L"*";
    assert(boot_selection(&cfg, entries, 3) == 1);
    preferences[2].value = L"removed.conf";
    assert(boot_selection(&cfg, entries, 3) == 0);
    entries[0].has_boot_count = 1;
    assert(boot_selection(&cfg, entries, 3) == 1);
    entries[1].has_boot_count = 1;
    entries[2].kind = ENTRY_KIND_FIRMWARE_SETUP;
    assert(boot_selection(&cfg, entries, 3) == 0 && cfg.timeout_sec == -1);

    /* A saved bootctl ID stays the same when the file is renamed. */
    entries[0].has_boot_count = 0;
    entries[1] = (BootEntry){.id = "second+2-1.conf", .has_boot_count = 1, .tries_left = 2};
    preferences[2].value = L"SECOND.conf";
    assert(boot_selection(&cfg, entries, 3) == 1);
    preferences[2].value = L"first.conf";
    preferences[3].value = L"second.conf";
    assert(boot_selection(&cfg, entries, 3) == 1 && !preferences[3].value);
    assert(boot_selection(&cfg, entries, 3) == 0);
    preferences[2].value = L"second+3.conf";
    assert(boot_selection(&cfg, entries, 3) == 0);
    preferences[2].value = L"second.conf";
    entries[1] = (BootEntry){.id = "second+0-3.conf", .has_boot_count = 1};
    assert(boot_selection(&cfg, entries, 3) == 0);
    preferences[3].value = L"second+0-3.conf";
    assert(boot_selection(&cfg, entries, 3) == 1 && !preferences[3].value);
    preferences[2].value = NULL;
    strcpy(cfg.default_pattern, "second.conf");
    assert(boot_selection(&cfg, entries, 3) == 0);
    entries[1] = (BootEntry){.id = "second+1.conf", .has_boot_count = 1, .tries_left = 1};
    assert(boot_selection(&cfg, entries, 3) == 1);
    entries[2] = (BootEntry){.id = "second.conf"};
    preferences[2].value = L"second.conf";
    assert(boot_selection(&cfg, entries, 3) == 2);
    gRT = NULL;
}

static int write_failure;

static EFI_STATUS EFIAPI open_counter(EFI_FILE_PROTOCOL *root, EFI_FILE_PROTOCOL **file,
                                      const CHAR16 *path, UINT64 mode, UINT64 attr) {
    assert(mode == (EFI_FILE_MODE_READ | EFI_FILE_MODE_WRITE) && !attr);
    const CHAR16 expected[] = L"\\loader\\entries\\finnos-a+1.conf";
    assert(!memcmp(path, expected, sizeof(expected)));
    if (write_failure == 1) return EFI_LOAD_ERROR;
    *file = root;
    ++open_files;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI rename_counter(EFI_FILE_PROTOCOL *file, const EFI_GUID *type,
                                        UINTN size, void *buf) {
    const CHAR16 expected[] = L"finnos-a+0-1.conf";
    const EFI_FILE_INFO *info = buf;
    assert(type == &gEfiFileInfoGuid && file && info->Size == size);
    assert(size == offsetof(EFI_FILE_INFO, FileName) + sizeof(expected));
    assert(!memcmp(info->FileName, expected, sizeof(expected)));
    return write_failure == 2 ? EFI_LOAD_ERROR : EFI_SUCCESS;
}

static EFI_STATUS EFIAPI flush_counter(EFI_FILE_PROTOCOL *file) {
    assert(file);
    return write_failure == 3 ? EFI_LOAD_ERROR : EFI_SUCCESS;
}

static int pending_image;

static EFI_STATUS EFIAPI load_stub(BOOLEAN policy, EFI_HANDLE parent, EFI_DEVICE_PATH_PROTOCOL *path,
                                   void *image, UINTN bytes, EFI_HANDLE *child) {
    assert(!policy && !parent && image && bytes == 1 && !pending_image);
    CHAR16 parsed[32];
    assert(path && image_file_path(path, parsed, 32));
    assert(!memcmp(parsed, L"\\kernel", sizeof(L"\\kernel")));
    pending_image = 1;
    *child = &pending_image;
    return EFI_SUCCESS;
}

static EFI_STATUS EFIAPI missing_image_protocol(EFI_HANDLE handle, const EFI_GUID *protocol,
                                                void **out) {
    assert(handle == &pending_image && protocol == &gEfiLoadedImageProtocolGuid && out);
    return EFI_NOT_FOUND;
}

static EFI_STATUS EFIAPI unload_stub(EFI_HANDLE child) {
    assert(child == &pending_image && pending_image);
    pending_image = 0;
    return EFI_SUCCESS;
}

static void test_missing_options(void) {
    EFI_DEVICE_PATH_PROTOCOL device[] = {{1, 1, 4}, {0x7f, 0xff, 4}};
    BootVolume volume = {.device = device};
    char buffer = 0;
    assert(start_image(&volume, L"\\kernel", &buffer, 1, "root=/dev/test") == EFI_LOAD_ERROR);
    assert(!pending_image && !live_buffers);
    device[0].Length = 0;
    assert(!child_device_path(device, L"\\kernel"));
}

static void test_counted_boot(void) {
    EFI_FILE_PROTOCOL root = {.Open = open_counter, .Close = close_file, .GetInfo = file_info,
                              .SetInfo = rename_counter, .Flush = flush_counter};
    for (write_failure = 0; write_failure <= 3; ++write_failure) {
        BootEntry entry = {.id = "finnos-a+1.conf", .has_boot_count = 1, .tries_left = 1};
        if (write_failure) {
            assert(boot_selected_entry(&(BootVolume){.root = &root}, &entry) == EFI_LOAD_ERROR);
        } else {
            assert(record_boot_attempt(&root, &entry));
        }
        if (write_failure == 1 || write_failure == 2) {
            assert(entry.tries_left == 1 && !strcmp(entry.id, "finnos-a+1.conf"));
        } else {
            assert(!entry.tries_left && entry.tries_done == 1);
            assert(!strcmp(entry.id, "finnos-a+0-1.conf"));
        }
        assert(!open_files);
    }
}

int main(void) {
    test_firmware_identity();
    test_boot_preferences();
    test_counted_boot();
    EFI_FILE_PROTOCOL root = {.Open = open_file, .Close = close_file,
                              .Read = read_data, .GetInfo = file_info};
    EFI_BOOT_SERVICES services = {.AllocatePool = allocate, .FreePool = release,
                                  .LoadImage = load_stub, .HandleProtocol = missing_image_protocol,
                                  .UnloadImage = unload_stub,
                                  .InstallMultipleProtocolInterfaces = fail_install};
    gBS = &services;
    LinuxInitrdProvider provider = {0};
    UINTN size = 0;
    uint8_t *data = NULL;
    const CHAR16 *name = L"\\initrd";

    /* An oversized archive reaches allocation, while the kernel cap stays put. */
    file_size = 207 * MIB;
    assert(!read_entire_file(&root, name, &data, &size));
    assert(largest_allocation == 0);
    assert(!read_file_bounded(&root, name, FINN_BOOT_INITRD_LIMIT, &data, &size));
    assert(largest_allocation == file_size + 1);
    largest_allocation = 0;
    assert(!read_file_bounded(&root, name, FINN_BOOT_INITRD_LIMIT - 306 * MIB, &data, &size));
    assert(largest_allocation == 0 && !open_files);

    file_size = 9 * MIB + 1;
    assert(read_file_bounded(&root, name, FINN_BOOT_INITRD_LIMIT, &data, &size));
    assert(read_calls == 10 && size == file_size && data[0] == 1);
    assert(data[size - 1] == 10 && data[size] == 0);
    release(data);
    short_eof = 1;
    assert(!read_file_bounded(&root, name, FINN_BOOT_INITRD_LIMIT, &data, &size));
    assert(!live_buffers && !open_files);
    short_eof = 0;

    /* LoadFile2 reports the exact combined size and retains archive order. */
    file_size = 3;
    for (int i = 0; i < 2; ++i) {
        assert(read_file_bounded(&root, name, FINN_BOOT_INITRD_LIMIT - provider.size,
                                 &provider.parts[i], &provider.lengths[i]));
        provider.size += provider.lengths[i];
        memset(provider.parts[i], 'a' + i, file_size);
        ++file_size;
    }
    uint8_t output[8] = {0};
    assert(initrd_load_file(&provider.proto, NULL, 0, &size, NULL) == EFI_BUFFER_TOO_SMALL);
    assert(size == 7);
    --size;
    assert(initrd_load_file(&provider.proto, NULL, 0, &size, output) == EFI_BUFFER_TOO_SMALL);
    assert(size == 7 && output[0] == 0);
    assert(initrd_load_file(&provider.proto, NULL, 0, &size, output) == EFI_SUCCESS);
    assert(size == 7 && !memcmp(output, "aaabbbb", 8));
    free_initrds(&provider);
    assert(!live_buffers && !open_files);

    /* Never start Linux with only part of the requested initial filesystem. */
    BootEntry entry = {.linux_path = "/linux", .initrd_paths = {"/first", "/x"},
                       .initrd_count = 2, .kind = ENTRY_KIND_BLS_LINUX};
    assert(boot_selected_entry(&(BootVolume){.root = &root}, &entry) == EFI_LOAD_ERROR);
    assert(!install_calls && !live_buffers && !open_files);
    entry.initrd_count = 1;
    assert(boot_selected_entry(&(BootVolume){.root = &root}, &entry) == EFI_LOAD_ERROR);
    assert(install_calls == 1 && !live_buffers && !open_files);
    test_missing_options();
    return 0;
}
