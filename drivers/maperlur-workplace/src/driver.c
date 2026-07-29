#include <ntddk.h>
#include <wdf.h>
#include <wdmsec.h>

#include "maperlur_workplace_protocol.h"

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_UNLOAD MaperLurWorkplaceEvtDriverUnload;
EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL MaperLurWorkplaceEvtIoDeviceControl;

static WDFDEVICE g_control_device = NULL;

static NTSTATUS
MaperLurWorkplaceCreateControlDevice(
    _In_ WDFDRIVER Driver
    );

static NTSTATUS
MaperLurWorkplaceValidateRequest(
    _In_reads_bytes_(InputLength) const MAPERLUR_WORKPLACE_REQUEST_HEADER* Header,
    _In_ size_t InputLength
    );

#ifdef ALLOC_PRAGMA
#pragma alloc_text(INIT, DriverEntry)
#pragma alloc_text(PAGE, MaperLurWorkplaceCreateControlDevice)
#pragma alloc_text(PAGE, MaperLurWorkplaceEvtDriverUnload)
#endif

NTSTATUS
DriverEntry(
    _In_ PDRIVER_OBJECT DriverObject,
    _In_ PUNICODE_STRING RegistryPath
    )
{
    WDF_DRIVER_CONFIG config;
    WDFDRIVER driver;
    NTSTATUS status;

    WDF_DRIVER_CONFIG_INIT(&config, WDF_NO_EVENT_CALLBACK);
    config.DriverInitFlags |= WdfDriverInitNonPnpDriver;
    config.EvtDriverUnload = MaperLurWorkplaceEvtDriverUnload;

    status = WdfDriverCreate(
        DriverObject,
        RegistryPath,
        WDF_NO_OBJECT_ATTRIBUTES,
        &config,
        &driver
        );
    if (!NT_SUCCESS(status)) {
        return status;
    }

    return MaperLurWorkplaceCreateControlDevice(driver);
}

static NTSTATUS
MaperLurWorkplaceCreateControlDevice(
    _In_ WDFDRIVER Driver
    )
{
    PWDFDEVICE_INIT device_init;
    WDF_IO_QUEUE_CONFIG queue_config;
    UNICODE_STRING device_name;
    UNICODE_STRING symbolic_link_name;
    NTSTATUS status;

    PAGED_CODE();

    device_init = WdfControlDeviceInitAllocate(Driver, &SDDL_DEVOBJ_SYS_ALL_ADM_ALL);
    if (device_init == NULL) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    RtlInitUnicodeString(&device_name, MAPERLUR_WORKPLACE_DEVICE_NT_NAME);
    status = WdfDeviceInitAssignName(device_init, &device_name);
    if (!NT_SUCCESS(status)) {
        WdfDeviceInitFree(device_init);
        return status;
    }

    status = WdfDeviceCreate(&device_init, WDF_NO_OBJECT_ATTRIBUTES, &g_control_device);
    if (!NT_SUCCESS(status)) {
        if (device_init != NULL) {
            WdfDeviceInitFree(device_init);
        }
        return status;
    }

    RtlInitUnicodeString(&symbolic_link_name, MAPERLUR_WORKPLACE_SYMBOLIC_LINK_NAME);
    status = WdfDeviceCreateSymbolicLink(g_control_device, &symbolic_link_name);
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_control_device);
        g_control_device = NULL;
        return status;
    }

    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(
        &queue_config,
        WdfIoQueueDispatchSequential
        );
    queue_config.EvtIoDeviceControl = MaperLurWorkplaceEvtIoDeviceControl;
    status = WdfIoQueueCreate(
        g_control_device,
        &queue_config,
        WDF_NO_OBJECT_ATTRIBUTES,
        WDF_NO_HANDLE
        );
    if (!NT_SUCCESS(status)) {
        WdfObjectDelete(g_control_device);
        g_control_device = NULL;
        return status;
    }

    WdfControlFinishInitializing(g_control_device);
    return STATUS_SUCCESS;
}

VOID
MaperLurWorkplaceEvtDriverUnload(
    _In_ WDFDRIVER Driver
    )
{
    PAGED_CODE();
    UNREFERENCED_PARAMETER(Driver);

    if (g_control_device != NULL) {
        WdfObjectDelete(g_control_device);
        g_control_device = NULL;
    }
}

VOID
MaperLurWorkplaceEvtIoDeviceControl(
    _In_ WDFQUEUE Queue,
    _In_ WDFREQUEST Request,
    _In_ size_t OutputBufferLength,
    _In_ size_t InputBufferLength,
    _In_ ULONG IoControlCode
    )
{
    const MAPERLUR_WORKPLACE_REQUEST_HEADER* header;
    MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE* response;
    size_t input_length;
    size_t output_length;
    NTSTATUS status;

    UNREFERENCED_PARAMETER(Queue);
    UNREFERENCED_PARAMETER(OutputBufferLength);
    UNREFERENCED_PARAMETER(InputBufferLength);

    status = WdfRequestRetrieveInputBuffer(
        Request,
        sizeof(MAPERLUR_WORKPLACE_REQUEST_HEADER),
        (PVOID*)&header,
        &input_length
        );
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    status = MaperLurWorkplaceValidateRequest(header, input_length);
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    if (IoControlCode != IOCTL_MAPERLUR_WORKPLACE(header->Operation)) {
        WdfRequestComplete(Request, STATUS_INVALID_DEVICE_REQUEST);
        return;
    }
    if (header->Operation != MaperLurWorkplaceQueryCapabilities) {
        WdfRequestComplete(Request, STATUS_NOT_IMPLEMENTED);
        return;
    }

    status = WdfRequestRetrieveOutputBuffer(
        Request,
        sizeof(MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE),
        (PVOID*)&response,
        &output_length
        );
    if (!NT_SUCCESS(status)) {
        WdfRequestComplete(Request, status);
        return;
    }

    RtlZeroMemory(response, sizeof(*response));
    response->Size = sizeof(*response);
    response->AbiVersion = MAPERLUR_WORKPLACE_ABI_VERSION;
    response->ImplementedOperationsMask =
        MAPERLUR_WORKPLACE_OPERATION_MASK(MaperLurWorkplaceQueryCapabilities);
    response->CapabilityFlags = MAPERLUR_WORKPLACE_CAPABILITY_CONTROL_DEVICE;
    response->RequestId = header->RequestId;

    WdfRequestCompleteWithInformation(Request, STATUS_SUCCESS, sizeof(*response));
}

static NTSTATUS
MaperLurWorkplaceValidateRequest(
    _In_reads_bytes_(InputLength) const MAPERLUR_WORKPLACE_REQUEST_HEADER* Header,
    _In_ size_t InputLength
    )
{
    if (Header->Size < sizeof(*Header) || Header->Size > InputLength) {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    if (Header->AbiVersion != MAPERLUR_WORKPLACE_ABI_VERSION) {
        return STATUS_REVISION_MISMATCH;
    }
    if (Header->Flags != 0 || Header->RequestId == 0) {
        return STATUS_INVALID_PARAMETER;
    }
    if (Header->Operation < MaperLurWorkplaceQueryCapabilities ||
        Header->Operation > MaperLurWorkplaceDestroyWorkplace) {
        return STATUS_INVALID_DEVICE_REQUEST;
    }
    return STATUS_SUCCESS;
}
