#pragma once

/*
 * MaperLur native-workplace ABI v1.
 *
 * This header is intentionally buildable without the WDK. The future KMDF
 * driver must include the WDK before using CTL_CODE. Authentication and user
 * credentials stay in the user-mode broker and must never cross this ABI.
 */

#include <stdint.h>

#define MAPERLUR_WORKPLACE_ABI_VERSION 1u
#define MAPERLUR_WORKPLACE_DEVICE_DOS_PATH L"\\\\.\\MaperLurWorkplace"
#define MAPERLUR_WORKPLACE_DEVICE_NT_NAME L"\\Device\\MaperLurWorkplace"
#define MAPERLUR_WORKPLACE_SYMBOLIC_LINK_NAME L"\\DosDevices\\MaperLurWorkplace"
#define MAPERLUR_WORKPLACE_DEVICE_TYPE 0x8000u
#define MAPERLUR_WORKPLACE_METHOD_BUFFERED 0u
#define MAPERLUR_WORKPLACE_FILE_READ_DATA 0x0001u
#define MAPERLUR_WORKPLACE_FILE_WRITE_DATA 0x0002u

#define MAPERLUR_WORKPLACE_CTL_CODE(DeviceType, Function, Method, Access) \
    (((DeviceType) << 16) | ((Access) << 14) | ((Function) << 2) | (Method))

typedef enum MAPERLUR_WORKPLACE_OPERATION {
    MaperLurWorkplaceQueryCapabilities = 0x800,
    MaperLurWorkplacePrepareWorkplace = 0x801,
    MaperLurWorkplaceAttachDisplay = 0x802,
    MaperLurWorkplaceAttachInputDevice = 0x803,
    MaperLurWorkplaceActivateWorkplace = 0x804,
    MaperLurWorkplaceDeactivateWorkplace = 0x805,
    MaperLurWorkplaceDestroyWorkplace = 0x806
} MAPERLUR_WORKPLACE_OPERATION;

typedef struct MAPERLUR_WORKPLACE_REQUEST_HEADER {
    uint32_t Size;
    uint32_t AbiVersion;
    uint32_t Operation;
    uint32_t Flags;
    uint64_t RequestId;
} MAPERLUR_WORKPLACE_REQUEST_HEADER;

typedef struct MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE {
    uint32_t Size;
    uint32_t AbiVersion;
    uint32_t ImplementedOperationsMask;
    uint32_t CapabilityFlags;
    uint64_t RequestId;
} MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE;

#define MAPERLUR_WORKPLACE_OPERATION_MASK(Operation) \
    (1u << ((uint32_t)(Operation) - (uint32_t)MaperLurWorkplaceQueryCapabilities))

#define MAPERLUR_WORKPLACE_CAPABILITY_CONTROL_DEVICE 0x00000001u

#define IOCTL_MAPERLUR_WORKPLACE(Operation)                                      \
    MAPERLUR_WORKPLACE_CTL_CODE(                                                 \
        MAPERLUR_WORKPLACE_DEVICE_TYPE,                                          \
        (Operation),                                                             \
        MAPERLUR_WORKPLACE_METHOD_BUFFERED,                                      \
        MAPERLUR_WORKPLACE_FILE_READ_DATA | MAPERLUR_WORKPLACE_FILE_WRITE_DATA)

#if defined(__cplusplus)
static_assert(sizeof(MAPERLUR_WORKPLACE_REQUEST_HEADER) == 24, "ABI header size changed");
static_assert(sizeof(MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE) == 24, "ABI response size changed");
#else
typedef char MAPERLUR_WORKPLACE_REQUEST_HEADER_must_be_24_bytes[
    sizeof(MAPERLUR_WORKPLACE_REQUEST_HEADER) == 24 ? 1 : -1];
typedef char MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE_must_be_24_bytes[
    sizeof(MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE) == 24 ? 1 : -1];
#endif
