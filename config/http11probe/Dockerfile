FROM mcr.microsoft.com/dotnet/sdk:10.0 AS build
ARG REVISION=3aec4fa002941f09ef474753d9300f7717a5a8a5
ADD https://github.com/http-arena/Http11Probe/archive/${REVISION}.tar.gz /probe.tar.gz
RUN mkdir /src && tar -xzf /probe.tar.gz -C /src --strip-components=1
RUN dotnet publish /src/src/Http11Probe.Cli --configuration Release --output /probe

FROM mcr.microsoft.com/dotnet/runtime:10.0
COPY --from=build /probe /probe
ENTRYPOINT ["dotnet", "/probe/Http11Probe.Cli.dll"]
