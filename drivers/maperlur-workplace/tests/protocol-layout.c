#include "../include/maperlur_workplace_protocol.h"

int main(void)
{
    MAPERLUR_WORKPLACE_REQUEST_HEADER request = {0};
    MAPERLUR_WORKPLACE_CAPABILITIES_RESPONSE response = {0};

    request.Size = (uint32_t)sizeof(request);
    request.AbiVersion = MAPERLUR_WORKPLACE_ABI_VERSION;
    request.Operation = MaperLurWorkplaceQueryCapabilities;
    request.RequestId = 1;

    response.Size = (uint32_t)sizeof(response);
    response.AbiVersion = MAPERLUR_WORKPLACE_ABI_VERSION;
    response.ImplementedOperationsMask =
        MAPERLUR_WORKPLACE_OPERATION_MASK(MaperLurWorkplaceQueryCapabilities);
    response.CapabilityFlags = MAPERLUR_WORKPLACE_CAPABILITY_CONTROL_DEVICE;
    response.RequestId = request.RequestId;

    return response.RequestId == request.RequestId ? 0 : 1;
}
