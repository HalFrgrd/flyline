FROM specific-bash-version

ENV EVP_VERSION=v0.22.0
ENV EVP_INSTALL_DIR=/usr/local/bin
RUN curl -sSfL https://raw.githubusercontent.com/HalFrgrd/evp/master/install.sh | sh

# Write helpful comments to root's bashrc instead of copying a file
RUN touch /root/.bashrc && \
printf '%s\n' \
'alias ll="ls -alF"' \
'export HISTTIMEFORMAT="%F %T  "' \
'enable flyline 2>/dev/null || enable -f /libflyline.so flyline' \
>> /root/.bashrc

RUN /bin/bash --version

COPY --from=built-artifact /libflyline.so /
COPY --from=e2e-runner /flyline-e2e /usr/local/bin/flyline-e2e

RUN script -q -c "/bin/bash -i -c \"flyline --version && echo 'SUCCESS: Test completed'\"" /dev/null
RUN flyline-e2e --bash /bin/bash --flyline /libflyline.so --evp /usr/local/bin/evp
