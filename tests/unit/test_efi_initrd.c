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

int main(void) {
    EFI_FILE_PROTOCOL root = {.Open = open_file, .Close = close_file,
                              .Read = read_data, .GetInfo = file_info};
    EFI_BOOT_SERVICES services = {.AllocatePool = allocate, .FreePool = release,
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
    assert(boot_selected_entry(NULL, &root, &entry) == EFI_LOAD_ERROR);
    assert(!install_calls && !live_buffers && !open_files);
    entry.initrd_count = 1;
    assert(boot_selected_entry(NULL, &root, &entry) == EFI_LOAD_ERROR);
    assert(install_calls == 1 && !live_buffers && !open_files);
    return 0;
}
